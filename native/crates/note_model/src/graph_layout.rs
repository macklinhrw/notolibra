//! The vault graph's force layout: the flat configuration of
//! `src/graph/graph.worker.ts`, ported from d3-force's algorithms
//! (`forceSimulation`, `forceLink`, `forceManyBody`, `forceX`/`forceY`,
//! `forceCollide`) rather than its code. No gpui; the app runs it on a
//! background thread.
//!
//! - **Forces, in d3's order:** links resting at 65 with strength 0.35 and
//!   d3's degree bias; many-body repulsion of −95 per node out to 900,
//!   approximated with a Barnes–Hut quadtree (θ = 0.9, as d3); a 0.015 pull
//!   to the origin on each axis; collision at `7 + min(10, 2√degree)`.
//! - **Cooling:** alpha starts at 0.8, decays by 0.035 a tick and stops
//!   below 0.001; velocities keep 60% a tick (`velocityDecay(0.4)`).
//! - **Collision** uses a uniform grid (cells the largest diameter wide)
//!   rather than d3's second quadtree: every pair closer than its radii is
//!   resolved once, as d3 does, in linear time.
//! - New nodes start on d3's phyllotaxis spiral; nodes of the previous graph
//!   keep their positions. A dragged node is pinned (`fx`, `fy`).
//! - **Opt-in, for other graphs** (the Learn applet's lessons): collision
//!   radii and link length of the caller's own ([`Simulation::set_radii`],
//!   [`Simulation::set_link_distance`]), a target point per node
//!   ([`Simulation::set_targets`], `forceX`/`forceY`), and groups, each
//!   pulled toward its own centre of mass ([`Simulation::set_groups`], as a
//!   `forceX`/`forceY` aimed at the group's centroid each tick), each node's
//!   own repulsion ([`Simulation::set_charges`], `manyBody.strength(d =>
//!   …)`), each link's own length and strength
//!   ([`Simulation::set_link_params`], `link.distance(l => …)` and
//!   `link.strength(l => …)`), and tethers: a node held at an offset from
//!   another, like a moon in orbit ([`Simulation::set_tethers`]; d3 has no
//!   such force, it is a `forceX`/`forceY` aimed at a moving point). The
//!   vault graph uses none of them.

/// d3's `lcg()`: the deterministic source of jiggle.
#[derive(Clone, Debug)]
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = (1_664_525u64.wrapping_mul(self.0).wrapping_add(1_013_904_223)) % 4_294_967_296;
        self.0 as f64 / 4_294_967_296.
    }

    /// `jiggle(random)`: a tiny nonzero offset for coincident points.
    fn jiggle(&mut self) -> f64 {
        (self.next() - 0.5) * 1e-6
    }
}

pub const LINK_DISTANCE: f64 = 65.;
pub const LINK_STRENGTH: f64 = 0.35;
pub const CHARGE: f64 = -95.;
pub const CHARGE_DISTANCE_MAX: f64 = 900.;
pub const CENTER_STRENGTH: f64 = 0.015;
pub const ALPHA_START: f64 = 0.8;
pub const ALPHA_DRAG: f64 = 0.25;
pub const ALPHA_MIN: f64 = 0.001;
pub const ALPHA_DECAY: f64 = 0.035;
/// `1 - velocityDecay(0.4)`.
pub const VELOCITY_KEEP: f64 = 0.6;
const THETA2: f64 = 0.81;

/// The quadtree's nodes, in an arena.
#[derive(Clone, Copy)]
struct Quad {
    /// Children (`u32::MAX` when empty); all empty for a leaf.
    children: [u32; 4],
    /// A leaf's first point; `next` chains coincident points.
    point: u32,
    /// The centre of strength and the summed strength.
    x: f64,
    y: f64,
    value: f64,
}

const NONE: u32 = u32::MAX;

impl Quad {
    fn empty() -> Quad {
        Quad { children: [NONE; 4], point: NONE, x: 0., y: 0., value: 0. }
    }

    fn leaf(&self) -> bool {
        self.children == [NONE; 4]
    }
}

pub struct Simulation {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    vx: Vec<f64>,
    vy: Vec<f64>,
    fixed: Vec<Option<(f64, f64)>>,
    links: Vec<(u32, u32)>,
    /// `count[source] / (count[source] + count[target])`.
    bias: Vec<f64>,
    radius: Vec<f64>,
    /// Each node's group, and the pull toward its group's centre.
    groups: Vec<Option<u32>>,
    group_strength: f64,
    link_distance: f64,
    /// Each node's target point, and the pull toward it on each axis.
    targets: Vec<Option<(f64, f64)>>,
    target_strength: (f64, f64),
    /// Per-node strengths, in place of `target_strength` (empty: none).
    node_strength: Vec<(f64, f64)>,
    /// Each node's repulsion, in place of [`CHARGE`] (empty: none).
    charges: Vec<f64>,
    /// Each link's resting length and strength (empty: the defaults).
    link_params: Vec<(f64, f64)>,
    /// Each node's tether (another node and the offset from it), and its pull.
    tethers: Vec<Option<(u32, f64, f64)>>,
    tether_strength: f64,
    pub alpha: f64,
    random: Lcg,
    // Scratch, kept between ticks.
    quads: Vec<Quad>,
    next: Vec<u32>,
    stack: Vec<(u32, f64, f64, f64)>,
    cells: Vec<u32>,
    starts: Vec<u32>,
    cell_of: Vec<u32>,
}

impl Simulation {
    /// A simulation of `degrees.len()` nodes joined by `links` (node
    /// indices); `start` gives a node's position when it has one.
    pub fn new(degrees: &[u32], links: Vec<(u32, u32)>, start: impl Fn(usize) -> Option<(f64, f64)>) -> Simulation {
        let n = degrees.len();
        let mut x = Vec::with_capacity(n);
        let mut y = Vec::with_capacity(n);
        let angle = std::f64::consts::PI * (3. - 5f64.sqrt());
        for i in 0..n {
            let (px, py) = start(i).unwrap_or_else(|| {
                let radius = 10. * (0.5 + i as f64).sqrt();
                let a = i as f64 * angle;
                (radius * a.cos(), radius * a.sin())
            });
            x.push(px);
            y.push(py);
        }
        let mut count = vec![0u32; n];
        for &(s, t) in &links {
            count[s as usize] += 1;
            count[t as usize] += 1;
        }
        let bias = links.iter().map(|&(s, t)| f64::from(count[s as usize]) / f64::from(count[s as usize] + count[t as usize])).collect();
        Simulation {
            x,
            y,
            vx: vec![0.; n],
            vy: vec![0.; n],
            fixed: vec![None; n],
            links,
            bias,
            radius: degrees.iter().map(|&d| f64::from(crate::graph::collision_radius(d))).collect(),
            groups: Vec::new(),
            group_strength: 0.,
            link_distance: LINK_DISTANCE,
            targets: Vec::new(),
            target_strength: (0., 0.),
            node_strength: Vec::new(),
            charges: Vec::new(),
            link_params: Vec::new(),
            tethers: Vec::new(),
            tether_strength: 0.,
            alpha: ALPHA_START,
            random: Lcg(1),
            quads: Vec::new(),
            next: Vec::new(),
            stack: Vec::new(),
            cells: Vec::new(),
            starts: Vec::new(),
            cell_of: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }

    /// Collision radii of the caller's own, one per node (larger drawn nodes).
    pub fn set_radii(&mut self, radii: Vec<f64>) {
        if radii.len() == self.len() {
            self.radius = radii;
        }
    }

    /// Groups (`None` for a node in none): each tick, every grouped node is
    /// pulled toward its group's centre of mass with `strength` (scaled by
    /// alpha, as d3's positioning forces are), so a group gathers.
    pub fn set_groups(&mut self, groups: Vec<Option<u32>>, strength: f64) {
        if groups.len() == self.len() {
            self.groups = groups;
            self.group_strength = strength;
        }
    }

    /// A target point per node (`None` for a free node), pulled toward with
    /// `strength_x` and `strength_y` (d3's `forceX` and `forceY` with a
    /// point per node): a strong x and a soft y keep a layered order while
    /// the other forces still space the nodes out.
    pub fn set_targets(&mut self, targets: Vec<Option<(f64, f64)>>, strength_x: f64, strength_y: f64) {
        if targets.len() == self.len() {
            self.targets = targets;
            self.target_strength = (strength_x, strength_y);
        }
    }

    /// Each node's own pull toward its target, `(x, y)`, in place of the
    /// strengths [`Simulation::set_targets`] gave (a row held firmer than others).
    pub fn set_target_strengths(&mut self, strengths: Vec<(f64, f64)>) {
        if strengths.len() == self.len() {
            self.node_strength = strengths;
        }
    }

    /// Links' resting length, in place of [`LINK_DISTANCE`] (larger nodes).
    pub fn set_link_distance(&mut self, distance: f64) {
        self.link_distance = distance;
    }

    /// Each node's repulsion, in place of [`CHARGE`] (0: none, so a small
    /// node doesn't push its neighbours about).
    pub fn set_charges(&mut self, charges: Vec<f64>) {
        if charges.len() == self.len() {
            self.charges = charges;
        }
    }

    /// Each link's resting length and strength, in `links`' order.
    pub fn set_link_params(&mut self, params: Vec<(f64, f64)>) {
        if params.len() == self.links.len() {
            self.link_params = params;
        }
    }

    /// Tethers: a node with `Some((other, dx, dy))` is pulled toward
    /// `other`'s position plus the offset, by `strength` of the gap each tick.
    /// Unlike the other forces the pull isn't scaled by alpha: a tethered
    /// node keeps up with a node being dragged, as a moon with its planet.
    pub fn set_tethers(&mut self, tethers: Vec<Option<(u32, f64, f64)>>, strength: f64) {
        if tethers.len() == self.len() && tethers.iter().flatten().all(|t| (t.0 as usize) < self.len()) {
            self.tethers = tethers;
            self.tether_strength = strength;
        }
    }

    fn charge_of(&self, node: usize) -> f64 {
        self.charges.get(node).copied().unwrap_or(CHARGE)
    }

    /// Whether it has cooled (`alpha < alphaMin`): d3's timer stops here.
    pub fn settled(&self) -> bool {
        self.alpha < ALPHA_MIN
    }

    /// Pins a node at a point, or (`None`) lets it go (`fx`, `fy`); either
    /// warms the layout to 0.25, as the worker's `drag` does.
    pub fn pin(&mut self, node: usize, at: Option<(f64, f64)>) {
        if node < self.len() {
            self.fixed[node] = at;
            if let Some((x, y)) = at {
                self.x[node] = x;
                self.y[node] = y;
            }
            self.alpha = ALPHA_DRAG;
        }
    }

    /// Positions as `f32` pairs, for drawing.
    pub fn positions(&self, out: &mut Vec<f32>) {
        out.clear();
        out.reserve(self.len() * 2);
        for i in 0..self.len() {
            out.push(self.x[i] as f32);
            out.push(self.y[i] as f32);
        }
    }

    /// One step (`simulation.tick()`).
    pub fn tick(&mut self) {
        self.alpha += (0. - self.alpha) * ALPHA_DECAY;
        let alpha = self.alpha;
        self.link(alpha);
        self.charge(alpha);
        for i in 0..self.len() {
            self.vx[i] += (0. - self.x[i]) * CENTER_STRENGTH * alpha;
        }
        for i in 0..self.len() {
            self.vy[i] += (0. - self.y[i]) * CENTER_STRENGTH * alpha;
        }
        self.gather(alpha);
        self.aim(alpha);
        self.tether();
        self.collide();
        for i in 0..self.len() {
            match self.fixed[i] {
                Some((fx, fy)) => {
                    self.x[i] = fx;
                    self.vx[i] = 0.;
                    self.y[i] = fy;
                    self.vy[i] = 0.;
                }
                None => {
                    self.vx[i] *= VELOCITY_KEEP;
                    self.x[i] += self.vx[i];
                    self.vy[i] *= VELOCITY_KEEP;
                    self.y[i] += self.vy[i];
                }
            }
        }
    }

    /// Pulls each node with a target toward it.
    fn aim(&mut self, alpha: f64) {
        for (i, target) in self.targets.iter().enumerate() {
            let (sx, sy) = self.node_strength.get(i).copied().unwrap_or(self.target_strength);
            if let Some((tx, ty)) = target {
                self.vx[i] += (tx - self.x[i]) * sx * alpha;
                self.vy[i] += (ty - self.y[i]) * sy * alpha;
            }
        }
    }

    /// Pulls each tethered node toward its place beside its anchor.
    fn tether(&mut self) {
        for (i, tether) in self.tethers.iter().enumerate() {
            if let Some((other, dx, dy)) = *tether {
                let o = other as usize;
                self.vx[i] += (self.x[o] + self.vx[o] + dx - self.x[i] - self.vx[i]) * self.tether_strength;
                self.vy[i] += (self.y[o] + self.vy[o] + dy - self.y[i] - self.vy[i]) * self.tether_strength;
            }
        }
    }

    /// Pulls each grouped node toward its group's centroid.
    fn gather(&mut self, alpha: f64) {
        if self.group_strength == 0. || self.groups.is_empty() {
            return;
        }
        let mut sums: std::collections::HashMap<u32, (f64, f64, f64)> = std::collections::HashMap::new();
        for (i, group) in self.groups.iter().enumerate() {
            if let Some(g) = group {
                let e = sums.entry(*g).or_insert((0., 0., 0.));
                e.0 += self.x[i];
                e.1 += self.y[i];
                e.2 += 1.;
            }
        }
        for i in 0..self.len() {
            if let Some(g) = self.groups[i]
                && let Some(&(sx, sy, n)) = sums.get(&g)
                && n > 1.
            {
                self.vx[i] += (sx / n - self.x[i]) * self.group_strength * alpha;
                self.vy[i] += (sy / n - self.y[i]) * self.group_strength * alpha;
            }
        }
    }

    fn link(&mut self, alpha: f64) {
        for (k, &(s, t)) in self.links.iter().enumerate() {
            let (s, t) = (s as usize, t as usize);
            let mut x = self.x[t] + self.vx[t] - self.x[s] - self.vx[s];
            if x == 0. {
                x = self.random.jiggle();
            }
            let mut y = self.y[t] + self.vy[t] - self.y[s] - self.vy[s];
            if y == 0. {
                y = self.random.jiggle();
            }
            let mut l = (x * x + y * y).sqrt();
            let (distance, strength) = self.link_params.get(k).copied().unwrap_or((self.link_distance, LINK_STRENGTH));
            l = (l - distance) / l * alpha * strength;
            x *= l;
            y *= l;
            let b = self.bias[k];
            self.vx[t] -= x * b;
            self.vy[t] -= y * b;
            self.vx[s] += x * (1. - b);
            self.vy[s] += y * (1. - b);
        }
    }

    /// Builds the quadtree of current positions, with each quad's strength
    /// and centre of strength (`visitAfter(accumulate)`). Returns the root's
    /// corner and width.
    fn build_tree(&mut self) -> (f64, f64, f64) {
        let n = self.len();
        self.quads.clear();
        self.next.clear();
        self.next.resize(n, NONE);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for i in 0..n {
            x0 = x0.min(self.x[i]);
            x1 = x1.max(self.x[i]);
            y0 = y0.min(self.y[i]);
            y1 = y1.max(self.y[i]);
        }
        let width = (x1 - x0).max(y1 - y0).max(1.) * (1. + 1e-9);
        self.quads.push(Quad::empty());
        for i in 0..n {
            self.insert(i as u32, x0, y0, width);
        }
        // Accumulate bottom-up: children always follow their parent in the
        // arena, so a reverse pass sees children first.
        for q in (0..self.quads.len()).rev() {
            let quad = self.quads[q];
            if quad.leaf() {
                let mut strength = 0.;
                let mut p = quad.point;
                let (px, py) = if p == NONE { (0., 0.) } else { (self.x[p as usize], self.y[p as usize]) };
                while p != NONE {
                    strength += self.charge_of(p as usize);
                    p = self.next[p as usize];
                }
                self.quads[q] = Quad { x: px, y: py, value: strength, ..quad };
            } else {
                let (mut strength, mut weight, mut x, mut y) = (0., 0., 0., 0.);
                for &c in &quad.children {
                    if c != NONE {
                        let child = self.quads[c as usize];
                        let w = child.value.abs();
                        if w > 0. {
                            strength += child.value;
                            weight += w;
                            x += w * child.x;
                            y += w * child.y;
                        }
                    }
                }
                let (cx, cy) = if weight > 0. { (x / weight, y / weight) } else { (0., 0.) };
                self.quads[q] = Quad { x: cx, y: cy, value: strength, ..quad };
            }
        }
        (x0, y0, width)
    }

    fn insert(&mut self, point: u32, x0: f64, y0: f64, width: f64) {
        let (px, py) = (self.x[point as usize], self.y[point as usize]);
        let (mut q, mut qx, mut qy, mut w) = (0usize, x0, y0, width);
        let mut depth = 0;
        loop {
            let quad = self.quads[q];
            if quad.leaf() {
                if quad.point == NONE {
                    self.quads[q].point = point;
                    return;
                }
                let other = quad.point;
                let (ox, oy) = (self.x[other as usize], self.y[other as usize]);
                if (ox == px && oy == py) || depth > 48 {
                    // Coincident: chained in the leaf.
                    self.next[point as usize] = quad.point;
                    self.quads[q].point = point;
                    return;
                }
                // Split: the leaf's points move down one level.
                self.quads[q].point = NONE;
                let half = w / 2.;
                let child = usize::from(ox >= qx + half) | (usize::from(oy >= qy + half) << 1);
                let at = self.quads.len() as u32;
                self.quads.push(Quad { point: other, ..Quad::empty() });
                self.quads[q].children[child] = at;
            }
            let half = w / 2.;
            let right = px >= qx + half;
            let below = py >= qy + half;
            let child = usize::from(right) | (usize::from(below) << 1);
            if right {
                qx += half;
            }
            if below {
                qy += half;
            }
            w = half;
            depth += 1;
            let next = self.quads[q].children[child];
            if next == NONE {
                let at = self.quads.len() as u32;
                self.quads.push(Quad { point, ..Quad::empty() });
                self.quads[q].children[child] = at;
                return;
            }
            q = next as usize;
        }
    }

    fn charge(&mut self, alpha: f64) {
        if self.len() < 2 {
            return;
        }
        let (x0, y0, width) = self.build_tree();
        let max2 = CHARGE_DISTANCE_MAX * CHARGE_DISTANCE_MAX;
        let mut stack = std::mem::take(&mut self.stack);
        for i in 0..self.len() {
            let (nx, ny) = (self.x[i], self.y[i]);
            let (mut dvx, mut dvy) = (0., 0.);
            stack.clear();
            stack.push((0, x0, y0, width));
            while let Some((q, qx, qy, w)) = stack.pop() {
                let quad = self.quads[q as usize];
                if quad.value == 0. {
                    continue;
                }
                let mut x = quad.x - nx;
                let mut y = quad.y - ny;
                let mut l = x * x + y * y;
                if w * w / THETA2 < l {
                    // Far enough: the quad acts as one body.
                    if l < max2 {
                        if x == 0. {
                            x = self.random.jiggle();
                            l += x * x;
                        }
                        if y == 0. {
                            y = self.random.jiggle();
                            l += y * y;
                        }
                        if l < 1. {
                            l = l.sqrt();
                        }
                        dvx += x * quad.value * alpha / l;
                        dvy += y * quad.value * alpha / l;
                    }
                    continue;
                }
                if !quad.leaf() {
                    let half = w / 2.;
                    for c in (0..4).rev() {
                        let child = quad.children[c];
                        if child != NONE {
                            stack.push((child, qx + if c & 1 == 1 { half } else { 0. }, qy + if c & 2 == 2 { half } else { 0. }, half));
                        }
                    }
                    continue;
                }
                if l >= max2 {
                    continue;
                }
                // A leaf near the node: each of its points.
                let mut p = quad.point;
                if p as usize != i || self.next[p as usize] != NONE {
                    if x == 0. {
                        x = self.random.jiggle();
                        l += x * x;
                    }
                    if y == 0. {
                        y = self.random.jiggle();
                        l += y * y;
                    }
                    if l < 1. {
                        l = l.sqrt();
                    }
                }
                while p != NONE {
                    if p as usize != i {
                        let w = self.charge_of(p as usize) * alpha / l;
                        dvx += x * w;
                        dvy += y * w;
                    }
                    p = self.next[p as usize];
                }
            }
            self.vx[i] += dvx;
            self.vy[i] += dvy;
        }
        self.stack = stack;
    }

    fn collide(&mut self) {
        let n = self.len();
        if n < 2 {
            return;
        }
        let largest = self.radius.iter().copied().fold(0., f64::max);
        let cell = (largest * 2.).max(1.);
        // Predicted positions, as d3's tree places them.
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for i in 0..n {
            let (px, py) = (self.x[i] + self.vx[i], self.y[i] + self.vy[i]);
            x0 = x0.min(px);
            x1 = x1.max(px);
            y0 = y0.min(py);
            y1 = y1.max(py);
        }
        // At most about four cells a node, however spread out the layout is.
        let cell = cell.max(((x1 - x0) * (y1 - y0) / (4 * n) as f64).sqrt());
        let columns = ((x1 - x0) / cell) as usize + 1;
        let rows = ((y1 - y0) / cell) as usize + 1;
        let (cell_x, cell_y) = (cell, cell);
        let locate = |px: f64, py: f64| -> (usize, usize) {
            ((((px - x0) / cell_x) as usize).min(columns - 1), (((py - y0) / cell_y) as usize).min(rows - 1))
        };
        // Counting sort of nodes into cells.
        self.starts.clear();
        self.starts.resize(columns * rows + 1, 0);
        self.cell_of.clear();
        for i in 0..n {
            let (cx, cy) = locate(self.x[i] + self.vx[i], self.y[i] + self.vy[i]);
            let c = (cy * columns + cx) as u32;
            self.cell_of.push(c);
            self.starts[c as usize + 1] += 1;
        }
        for c in 0..columns * rows {
            self.starts[c + 1] += self.starts[c];
        }
        self.cells.clear();
        self.cells.resize(n, 0);
        let mut fill = self.starts.clone();
        for i in 0..n {
            let c = self.cell_of[i] as usize;
            self.cells[fill[c] as usize] = i as u32;
            fill[c] += 1;
        }
        for i in 0..n {
            let ri = self.radius[i];
            let ri2 = ri * ri;
            let xi = self.x[i] + self.vx[i];
            let yi = self.y[i] + self.vy[i];
            let c = self.cell_of[i] as usize;
            let (cx, cy) = (c % columns, c / columns);
            for gy in cy.saturating_sub(1)..=(cy + 1).min(rows - 1) {
                for gx in cx.saturating_sub(1)..=(cx + 1).min(columns - 1) {
                    let g = gy * columns + gx;
                    for k in self.starts[g]..self.starts[g + 1] {
                        let j = self.cells[k as usize] as usize;
                        if j <= i {
                            continue;
                        }
                        let rj = self.radius[j];
                        let r = ri + rj;
                        let mut x = xi - self.x[j] - self.vx[j];
                        let mut y = yi - self.y[j] - self.vy[j];
                        let mut l = x * x + y * y;
                        if l < r * r {
                            if x == 0. {
                                x = self.random.jiggle();
                                l += x * x;
                            }
                            if y == 0. {
                                y = self.random.jiggle();
                                l += y * y;
                            }
                            let d = l.sqrt();
                            let push = (r - d) / d;
                            x *= push;
                            y *= push;
                            let rj2 = rj * rj;
                            let share = rj2 / (ri2 + rj2);
                            self.vx[i] += x * share;
                            self.vy[i] += y * share;
                            self.vx[j] -= x * (1. - share);
                            self.vy[j] -= y * (1. - share);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distance(sim: &Simulation, a: usize, b: usize) -> f64 {
        ((sim.x[a] - sim.x[b]).powi(2) + (sim.y[a] - sim.y[b]).powi(2)).sqrt()
    }

    #[test]
    fn a_linked_pair_settles_near_its_rest_length_and_cools() {
        let mut sim = Simulation::new(&[1, 1], vec![(0, 1)], |_| None);
        let mut ticks = 0;
        while !sim.settled() {
            sim.tick();
            ticks += 1;
        }
        // 0.8 → 0.001 at 3.5% a tick.
        assert!((185..=195).contains(&ticks), "{ticks}");
        let d = distance(&sim, 0, 1);
        assert!(d > 40. && d < 120., "{d}");
    }

    #[test]
    fn unlinked_nodes_repel_and_never_overlap() {
        let mut sim = Simulation::new(&[0; 50], Vec::new(), |_| Some((0., 0.)));
        for _ in 0..300 {
            sim.tick();
        }
        for a in 0..50 {
            for b in a + 1..50 {
                assert!(distance(&sim, a, b) > 7., "{a} {b} {}", distance(&sim, a, b));
            }
        }
    }

    #[test]
    fn barnes_hut_matches_exact_repulsion_closely() {
        // Few enough nodes that the tree is exact for most pairs; compare the
        // first tick's velocities with a direct sum.
        let n = 200;
        let start = |i: usize| Some(((i * 37 % 101) as f64 * 9., (i * 61 % 97) as f64 * 7.));
        let mut sim = Simulation::new(&vec![0; n], Vec::new(), start);
        sim.charge(0.5);
        let (mut worst, mut scale) = (0f64, 0f64);
        for i in 0..n {
            let (mut ex, mut ey) = (0., 0.);
            let (xi, yi) = start(i).unwrap();
            for j in 0..n {
                if i != j {
                    let (xj, yj) = start(j).unwrap();
                    let (x, y) = (xj - xi, yj - yi);
                    let l = x * x + y * y;
                    if l < CHARGE_DISTANCE_MAX * CHARGE_DISTANCE_MAX {
                        ex += x * CHARGE * 0.5 / l;
                        ey += y * CHARGE * 0.5 / l;
                    }
                }
            }
            worst = worst.max(((sim.vx[i] - ex).powi(2) + (sim.vy[i] - ey).powi(2)).sqrt());
            scale = scale.max((ex * ex + ey * ey).sqrt());
        }
        assert!(worst < scale * 0.15, "{worst} of {scale}");
    }

    #[test]
    fn a_pinned_node_stays_and_keeps_positions_given() {
        let mut sim = Simulation::new(&[1, 1, 0], vec![(0, 1)], |i| (i == 2).then_some((500., 500.)));
        assert_eq!((sim.x[2], sim.y[2]), (500., 500.));
        sim.pin(0, Some((10., 20.)));
        assert_eq!(sim.alpha, ALPHA_DRAG);
        for _ in 0..50 {
            sim.tick();
        }
        assert_eq!((sim.x[0], sim.y[0]), (10., 20.));
        sim.pin(0, None);
        sim.tick();
        assert_ne!((sim.x[0], sim.y[0]), (10., 20.));
    }

    #[test]
    fn a_large_graph_ticks_quickly() {
        let n = 4000;
        let links: Vec<(u32, u32)> =
            (0..n as u32).flat_map(|i| [(i, (i * 7 + 1) % n as u32), (i, (i * 13 + 5) % n as u32)]).filter(|(a, b)| a != b).collect();
        let mut degrees = vec![0u32; n];
        for &(a, b) in &links {
            degrees[a as usize] += 1;
            degrees[b as usize] += 1;
        }
        let mut sim = Simulation::new(&degrees, links, |_| None);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            sim.tick();
        }
        let per_tick = started.elapsed().as_secs_f64() * 1000. / 20.;
        eprintln!("4,000 nodes, 8,000 links: {per_tick:.2} ms a tick");
        assert!(sim.x.iter().all(|x| x.is_finite()));
        assert!(per_tick < 200., "{per_tick}");
    }

    #[test]
    fn a_group_gathers_and_radii_keep_nodes_apart() {
        // Ten unlinked nodes; the even ones are a group.
        let spread = |grouped: bool| {
            let mut sim = Simulation::new(&[0; 10], Vec::new(), |_| None);
            sim.set_radii(vec![30.; 10]);
            if grouped {
                sim.set_groups((0..10).map(|i| (i % 2 == 0).then_some(0)).collect(), 0.3);
            }
            while !sim.settled() {
                sim.tick();
            }
            let members: Vec<usize> = (0..10).step_by(2).collect();
            let (cx, cy) = (members.iter().map(|&i| sim.x[i]).sum::<f64>() / 5., members.iter().map(|&i| sim.y[i]).sum::<f64>() / 5.);
            let mean = members.iter().map(|&i| (sim.x[i] - cx).hypot(sim.y[i] - cy)).sum::<f64>() / 5.;
            let closest = (0..10)
                .flat_map(|a| (0..10).filter(move |&b| b > a).map(move |b| (a, b)))
                .map(|(a, b)| (sim.x[a] - sim.x[b]).hypot(sim.y[a] - sim.y[b]))
                .fold(f64::INFINITY, f64::min);
            (mean, closest)
        };
        let (apart, _) = spread(false);
        let (together, closest) = spread(true);
        assert!(together < apart * 0.8, "grouped {together:.1}, ungrouped {apart:.1}");
        assert!(closest > 50., "nodes overlap: {closest:.1}");
    }

    #[test]
    fn targets_hold_an_order() {
        // A chain of five, each target 100 to the right of the last.
        let links: Vec<(u32, u32)> = (0..4).map(|i| (i, i + 1)).collect();
        let mut sim = Simulation::new(&[1, 2, 2, 2, 1], links, |_| None);
        sim.set_targets((0..5).map(|i| Some((f64::from(i) * 100. - 200., 0.))).collect(), 0.6, 0.1);
        while !sim.settled() {
            sim.tick();
        }
        assert!((0..4).all(|i| sim.x[i] + 50. < sim.x[i + 1]), "{:?}", sim.x);
        assert!(sim.y.iter().all(|y| y.abs() < 40.), "{:?}", sim.y);
    }

    #[test]
    fn a_tethered_node_keeps_its_place_beside_its_anchor_even_dragged() {
        // Two anchors linked; a moon tethered 30 above the first, with no charge of its own.
        let mut sim = Simulation::new(&[1, 1, 0], vec![(0, 1)], |i| Some([(0., 0.), (100., 0.), (5., 5.)][i]));
        sim.set_charges(vec![-95., -95., 0.]);
        sim.set_link_params(vec![(120., 0.5)]);
        sim.set_tethers(vec![None, None, Some((0, 0., -30.))], 0.3);
        while !sim.settled() {
            sim.tick();
        }
        assert!((distance(&sim, 0, 1) - 120.).abs() < 6., "{}", distance(&sim, 0, 1));
        assert!((sim.x[2] - sim.x[0]).abs() < 1. && (sim.y[2] - (sim.y[0] - 30.)).abs() < 1., "{:?} {:?}", sim.x, sim.y);
        // Dragged far away, its moon follows.
        sim.pin(0, Some((400., 300.)));
        for _ in 0..60 {
            sim.tick();
        }
        assert!((sim.x[2] - 400.).abs() < 1. && (sim.y[2] - 270.).abs() < 1., "{:?} {:?}", sim.x, sim.y);
    }

    #[test]
    fn a_node_without_charge_pushes_nothing() {
        let run = |charges: Vec<f64>| {
            let mut sim = Simulation::new(&[0, 0], Vec::new(), |i| Some([(0., 0.), (40., 0.)][i]));
            sim.set_charges(charges);
            sim.set_radii(vec![1., 1.]);
            for _ in 0..50 {
                sim.tick();
            }
            distance(&sim, 0, 1)
        };
        // Only the pull to the centre acts on an uncharged pair: it never moves apart.
        let (none, charged) = (run(vec![0., 0.]), run(vec![-95., -95.]));
        assert!(none <= 40. && charged > 60., "{none} {charged}");
    }
}
