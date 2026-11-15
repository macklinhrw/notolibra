//! Tessera's `tests/buffer.test.ts`, and a convergence property test with
//! peers exchanging ops directly in random orders.

use text_crdt::{Bias, Edit, History, Op, Patch, TextBuffer, apply_patches, map_offset};

/// A seeded random number generator (mulberry32), so a failure can be replayed.
fn random_from(mut seed: u32) -> impl FnMut() -> f64 {
    move || {
        seed = seed.wrapping_add(0x6d2b79f5);
        let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64) / 4294967296.
    }
}

fn edit(start: usize, end: usize, text: &str) -> Edit {
    Edit { start, end, text: text.into() }
}

/// A replica wired up like the app's: ops out to the hub, ops in from it, a
/// mirror of its text that its patches must keep equal.
struct Peer {
    buffer: TextBuffer,
    history: History,
    outbox: Vec<Op>,
    inbox: Vec<Op>,
    mirror: String,
}

impl Peer {
    fn new(replica: u64, hub: &TextBuffer) -> Peer {
        let buffer = TextBuffer::from_state(replica, &hub.state());
        let mirror = buffer.text();
        Peer { buffer, history: History::new(), outbox: Vec::new(), inbox: Vec::new(), mirror }
    }

    fn follow(&mut self, patches: &[Patch]) {
        apply_patches(&mut self.mirror, patches);
        assert_eq!(self.mirror, self.buffer.text(), "patches must reproduce the text");
    }

    fn edit(&mut self, edits: &[Edit]) -> Vec<Op> {
        let change = self.buffer.edit(edits);
        self.follow(&change.patches);
        self.outbox.extend(change.ops.iter().cloned());
        change.ops
    }

    fn undo(&mut self) {
        if let Some(change) = self.history.undo(&mut self.buffer) {
            self.follow(&change.patches);
            self.outbox.extend(change.ops);
        }
    }

    fn redo(&mut self) {
        if let Some(change) = self.history.redo(&mut self.buffer) {
            self.follow(&change.patches);
            self.outbox.extend(change.ops);
        }
    }

    fn receive(&mut self, count: usize) {
        let ops: Vec<Op> = self.inbox.drain(..count).collect();
        let change = self.buffer.apply(&ops);
        self.follow(&change.patches);
    }
}

/// The relay's job: apply a peer's ops, then forward them to every other peer.
fn deliver_to_hub(from: usize, hub: &mut TextBuffer, peers: &mut [Peer], count: Option<usize>) {
    let count = count.unwrap_or(peers[from].outbox.len());
    let ops: Vec<Op> = peers[from].outbox.drain(..count).collect();
    hub.apply(&ops);
    for (i, other) in peers.iter_mut().enumerate() {
        if i != from {
            other.inbox.extend(ops.iter().cloned());
        }
    }
}

#[test]
fn reads_and_local_edits() {
    let mut buffer = TextBuffer::new(1);
    buffer.edit(&[edit(0, 0, "hello\nworld")]);
    assert_eq!(buffer.text(), "hello\nworld");
    assert_eq!(buffer.line_count(), 2);
    assert_eq!(buffer.line(1), "world");
    assert_eq!(buffer.point_at(7), (1, 1));
    assert_eq!(buffer.offset_at(1, 3), 9);
    buffer.edit(&[edit(0, 5, "goodbye")]);
    assert_eq!(buffer.text(), "goodbye\nworld");
    buffer.edit(&[edit(0, 0, "> "), edit(8, 8, "> ")]);
    assert_eq!(buffer.text(), "> goodbye\n> world");
}

#[test]
fn long_text_is_split_into_fragments_that_still_read_back_exactly() {
    let mut buffer = TextBuffer::new(1);
    let text: String = (0..3000).map(|i| format!("line {i} {}", "x".repeat(i % 50))).collect::<Vec<_>>().join("\n");
    buffer.edit(&[edit(0, 0, &text)]);
    assert_eq!(buffer.text(), text);
    assert_eq!(buffer.line_count(), 3000);
    assert_eq!(buffer.line(1234), format!("line 1234 {}", "x".repeat(1234 % 50)));
    let offset = text.find("line 2000").unwrap();
    assert_eq!(buffer.point_at(offset), (2000, 0));
}

#[test]
fn multibyte_text_is_cut_only_at_character_boundaries() {
    let mut buffer = TextBuffer::new(1);
    let text = "é日本語🙂".repeat(300); // past one 512-byte chunk, with no ASCII to cut at
    buffer.edit(&[edit(0, 0, &text)]);
    assert_eq!(buffer.text(), text);
    let at = text.char_indices().nth(400).unwrap().0;
    buffer.edit(&[edit(at, at, "x")]);
    let mut expected = text.clone();
    expected.insert(at, 'x');
    assert_eq!(buffer.text(), expected);
    let anchor = buffer.anchor_at(at + 1, Bias::Left);
    assert_eq!(buffer.resolve(anchor), at + 1);
}

#[test]
fn replicas_converge_whatever_order_their_ops_arrive_in() {
    for seed in 1..=300 {
        let mut random = random_from(seed);
        let mut hub = TextBuffer::new(0);
        hub.edit(&[edit(0, 0, "The quick brown fox\njumps over\nthe lazy dog\n")]);
        let mut peers: Vec<Peer> = [1, 2, 3].iter().map(|r| Peer::new(*r, &hub)).collect();
        for _ in 0..120 {
            let p = (random() * peers.len() as f64) as usize;
            let roll = random();
            if roll < 0.45 {
                // One to three non-overlapping edits at once, like multiple cursors.
                let length = peers[p].buffer.len();
                let count = 1 + (random() * 3.) as usize * 2;
                let mut points: Vec<usize> = (0..count).map(|_| (random() * (length + 1) as f64) as usize).collect();
                points.sort();
                let mut edits = Vec::new();
                let mut i = 0;
                while i + 1 < points.len() {
                    let end = if random() < 0.5 { points[i] } else { points[i + 1] };
                    let text = if random() < 0.8 { &"ab\nc"[..1 + (random() * 4.) as usize] } else { "" };
                    edits.push(edit(points[i], end, text));
                    i += 2;
                }
                if edits.is_empty() {
                    edits.push(edit(points[0], points[0], "z"));
                }
                let edits: Vec<Edit> = edits.into_iter().filter(|e| !e.text.is_empty() || e.end > e.start).collect();
                let ops = peers[p].edit(&edits);
                peers[p].history.record(&ops, 0);
            } else if roll < 0.55 {
                peers[p].undo();
            } else if roll < 0.6 {
                peers[p].redo();
            } else if roll < 0.8 {
                if !peers[p].outbox.is_empty() {
                    let count = 1 + (random() * peers[p].outbox.len() as f64) as usize;
                    deliver_to_hub(p, &mut hub, &mut peers, Some(count));
                }
            } else {
                let count = (random() * (peers[p].inbox.len() + 1) as f64) as usize;
                peers[p].receive(count);
            }
        }
        // Deliver everything still in flight.
        for p in 0..peers.len() {
            deliver_to_hub(p, &mut hub, &mut peers, None);
        }
        for peer in &mut peers {
            let count = peer.inbox.len();
            peer.receive(count);
        }
        let text = hub.text();
        for peer in &peers {
            assert_eq!(peer.buffer.text(), text, "seed {seed}: replica {} diverged", peer.buffer.replica());
        }
        // Anchors name characters, so they resolve to the same place on every replica.
        for _ in 0..10 {
            let offset = (random() * (text.len() + 1) as f64) as usize;
            let bias = if random() < 0.5 { Bias::Left } else { Bias::Right };
            let anchor = peers[0].buffer.anchor_at(offset, bias);
            assert_eq!(peers[0].buffer.resolve(anchor), offset);
            for peer in &peers {
                assert_eq!(peer.buffer.resolve(anchor), offset);
            }
            assert_eq!(hub.resolve(anchor), offset);
        }
        // A new replica started from any replica's state matches too.
        assert_eq!(TextBuffer::from_state(9, &peers[2].buffer.state()).text(), text);
    }
}

/// Peers exchanging ops directly, with no relay: each peer's ops reach each
/// other peer in the order they were made, but different senders' ops
/// interleave arbitrarily, and a peer only sends what it has seen (causal
/// delivery). Every peer must end with the same text, whatever the
/// interleaving, including multi-byte text.
#[test]
fn concurrent_edits_converge_in_any_delivery_order() {
    const PIECES: [&str; 6] = ["a", "bc", "\n", "é", "日本", "🙂 "];
    for seed in 1..=400 {
        let mut random = random_from(seed * 7919);
        let start = "Shared text\nwith two lines\n";
        let mut base = TextBuffer::new(0);
        base.edit(&[edit(0, 0, start)]);
        let mut peers: Vec<TextBuffer> = (1..=4).map(|r| base.fork(r * 1_000_003)).collect();
        let mut histories: Vec<History> = (0..4).map(|_| History::new()).collect();
        // Per (sender, receiver): ops not yet delivered, in order.
        let mut queues: Vec<Vec<Vec<Op>>> = vec![vec![Vec::new(); 4]; 4];
        for _ in 0..150 {
            let p = (random() * 4.) as usize;
            let roll = random();
            let ops = if roll < 0.6 {
                let length = peers[p].len();
                let boundary = |b: &TextBuffer, at: usize| {
                    let text = b.text();
                    let mut at = at.min(text.len());
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    at
                };
                let from = boundary(&peers[p], (random() * (length + 1) as f64) as usize);
                let to = boundary(&peers[p], from + (random() * 4.) as usize).max(from);
                let text = if random() < 0.75 { PIECES[(random() * PIECES.len() as f64) as usize] } else { "" };
                if text.is_empty() && from == to {
                    continue;
                }
                let change = peers[p].edit(&[edit(from, to, text)]);
                histories[p].record(&change.ops, 0);
                histories[p].close();
                change.ops
            } else if roll < 0.7 {
                match histories[p].undo(&mut peers[p]) {
                    Some(change) => change.ops,
                    None => continue,
                }
            } else {
                // Deliver some of one sender's queue to this peer.
                let from = (random() * 4.) as usize;
                if from != p && !queues[from][p].is_empty() {
                    let count = 1 + (random() * queues[from][p].len() as f64) as usize;
                    let ops: Vec<Op> = queues[from][p].drain(..count).collect();
                    // What this peer then sends on must follow what it received:
                    // it forwards them to everyone else too (gossip).
                    let fresh = peers[p].apply(&ops).ops;
                    for q in 0..4 {
                        if q != p {
                            queues[p][q].extend(fresh.iter().cloned());
                        }
                    }
                }
                continue;
            };
            for q in 0..4 {
                if q != p {
                    queues[p][q].extend(ops.iter().cloned());
                }
            }
        }
        // Drain everything, round by round, until nothing moves.
        loop {
            let mut moved = false;
            for from in 0..4 {
                for to in 0..4 {
                    if from == to || queues[from][to].is_empty() {
                        continue;
                    }
                    moved = true;
                    let ops: Vec<Op> = std::mem::take(&mut queues[from][to]);
                    let fresh = peers[to].apply(&ops).ops;
                    for q in 0..4 {
                        if q != to {
                            queues[to][q].extend(fresh.iter().cloned());
                        }
                    }
                }
            }
            if !moved {
                break;
            }
        }
        let text = peers[0].text();
        for peer in &peers {
            assert_eq!(peer.text(), text, "seed {seed}: replica {} diverged", peer.replica());
        }
    }
}

#[test]
fn rejecting_an_agents_edits_keeps_the_users_and_undo_brings_them_back() {
    let mut hub = TextBuffer::new(0);
    hub.edit(&[edit(0, 0, "function add(a, b) {\n  return a + b;\n}\n")]);
    let mut peers = vec![Peer::new(1, &hub), Peer::new(2, &hub)];
    let (user, agent) = (0, 1);

    // The agent streams a comment in, one character at a time, and edits the body.
    for c in "/** Adds two numbers. */\n".chars() {
        let at = peers[agent].buffer.text().find("function").unwrap();
        peers[agent].edit(&[edit(at, at, &c.to_string())]);
    }
    let body = peers[agent].buffer.text().find("a + b;").unwrap() + "a + b;".len();
    peers[agent].edit(&[edit(body, body, " // the sum")]);
    // Meanwhile the user, who hasn't seen any of it yet, types on the same lines.
    let ops = peers[user].edit(&[edit(0, 0, "export ")]);
    peers[user].history.record(&ops, 0);
    let plus = peers[user].buffer.text().find("a + b").unwrap();
    let ops = peers[user].edit(&[edit(plus, plus + 5, "b + a")]);
    peers[user].history.record(&ops, 0);

    for p in 0..2 {
        deliver_to_hub(p, &mut hub, &mut peers, None);
    }
    for peer in &mut peers {
        let count = peer.inbox.len();
        peer.receive(count);
    }
    // Both inserted at offset 0 at the same moment: the higher id goes first, on every replica.
    let merged = "/** Adds two numbers. */\nexport function add(a, b) {\n  return b + a; // the sum\n}\n";
    assert_eq!(peers[user].buffer.text(), merged);
    assert_eq!(peers[agent].buffer.text(), merged);

    // Reject: flip every agent edit in effect, as one undoable step of the user's.
    let ids: Vec<_> = peers[user].buffer.authored_by(2).iter().copied().filter(|id| !peers[user].buffer.is_undone(*id)).collect();
    let change = peers[user].buffer.flip(&ids);
    peers[user].follow(&change.patches);
    peers[user].outbox.extend(change.ops);
    peers[user].history.push(ids);
    deliver_to_hub(user, &mut hub, &mut peers, None);
    let count = peers[agent].inbox.len();
    peers[agent].receive(count);
    let user_only = "export function add(a, b) {\n  return b + a;\n}\n";
    assert_eq!(peers[user].buffer.text(), user_only);
    assert_eq!(peers[agent].buffer.text(), user_only);
    assert_eq!(hub.text(), user_only);

    // The rejection is the user's own step, so undo takes it back.
    peers[user].undo();
    assert_eq!(peers[user].buffer.text(), merged);
    // And undoing the user's own typing leaves the agent's work alone.
    peers[user].undo();
    peers[user].undo();
    assert_eq!(peers[user].buffer.text(), "/** Adds two numbers. */\nfunction add(a, b) {\n  return a + b; // the sum\n}\n");
}

#[test]
fn anchors_follow_edits_collapse_when_their_text_is_deleted_and_come_back_on_undo() {
    let mut buffer = TextBuffer::new(1);
    let mut history = History::new();
    let ops = buffer.edit(&[edit(0, 0, "let total = 1;")]).ops;
    history.record(&ops, 0);
    history.close();
    let start = buffer.anchor_at(4, Bias::Right); // before "total"
    let end = buffer.anchor_at(9, Bias::Left); // after "total"
    let ops = buffer.edit(&[edit(0, 0, "// sum\n")]).ops;
    history.record(&ops, 0);
    assert_eq!(buffer.slice(buffer.resolve(start), buffer.resolve(end)), "total");
    history.close();
    let (from, to) = (buffer.resolve(start), buffer.resolve(end));
    let ops = buffer.edit(&[edit(from, to, "")]).ops;
    history.record(&ops, 0);
    assert_eq!(buffer.resolve(start), buffer.resolve(end));
    history.undo(&mut buffer);
    assert_eq!(buffer.slice(buffer.resolve(start), buffer.resolve(end)), "total");
}

#[test]
fn map_offset_moves_offsets_through_patches() {
    let patches = [Patch { start: 2, end: 2, text: "xx".into() }, Patch { start: 6, end: 8, text: String::new() }];
    assert_eq!(map_offset(1, &patches, Bias::Right), 1);
    assert_eq!(map_offset(2, &patches, Bias::Left), 2);
    assert_eq!(map_offset(2, &patches, Bias::Right), 4);
    assert_eq!(map_offset(5, &patches, Bias::Right), 6); // past the insertion to 7, then into the deletion at 6
    assert_eq!(map_offset(9, &patches, Bias::Right), 9);
}
