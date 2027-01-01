//! Message threading: the JWZ algorithm over Message-ID, References, and
//! In-Reply-To (plan, Section 6; ADR-0056). No subject fallback.
//!
//! Every input field is server data, so the code assumes hostile input:
//! duplicate or missing Message-IDs, references that form loops, a message
//! that references itself, and chains thousands deep. Links that would make a
//! loop are refused, only the last [`MAX_REFERENCES`] references count, and
//! every walk uses an explicit stack (no recursion), so depth cannot overflow
//! the call stack.

use std::collections::HashMap;

/// References considered per message (the most recent ones).
pub const MAX_REFERENCES: usize = 32;
/// Deepest indentation reported; deeper replies are shown at this depth.
pub const MAX_DEPTH: u32 = 32;
/// Longest parent chain the loop check walks. A link whose check would walk
/// further is refused (that reply starts its own thread), which keeps
/// hostile reply chains linear instead of quadratic. Real threads are far
/// shallower, and indentation stops at [`MAX_DEPTH`] anyway.
const MAX_LOOP_WALK: usize = 256;

/// One message to thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadInput {
    pub id: i64,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    /// Oldest first, as in the header.
    pub references: Vec<String>,
    /// Unix seconds; `None` sorts as oldest.
    pub date: Option<i64>,
}

/// One row of the threaded list, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadRow {
    pub id: i64,
    /// 0 for a thread's first row; capped at [`MAX_DEPTH`].
    pub depth: u32,
    /// Id of the thread's first row (the same for every row of a thread).
    pub thread_id: i64,
}

#[derive(Default)]
struct Container {
    /// Index into the input slice.
    message: Option<usize>,
    parent: Option<usize>,
    children: Vec<usize>,
}

fn normalize(id: &str) -> Option<String> {
    let t = id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    (!t.is_empty()).then(|| t.to_owned())
}

struct Arena {
    nodes: Vec<Container>,
    by_id: HashMap<String, usize>,
}

impl Arena {
    fn node(&mut self, key: &str) -> usize {
        if let Some(&i) = self.by_id.get(key) {
            return i;
        }
        let i = self.nodes.len();
        self.nodes.push(Container::default());
        self.by_id.insert(key.to_owned(), i);
        i
    }

    fn parent(&self, i: usize) -> Option<usize> {
        self.nodes.get(i).and_then(|c| c.parent)
    }

    /// Whether `ancestor` is `node` or above it, or the chain above `node`
    /// is longer than [`MAX_LOOP_WALK`] (treated as "might loop"). Parent
    /// chains are acyclic (every link is checked here first), so the walk
    /// ends.
    fn reaches(&self, node: usize, ancestor: usize) -> bool {
        let mut cur = Some(node);
        let mut steps = 0;
        while let Some(c) = cur {
            if c == ancestor || steps >= MAX_LOOP_WALK {
                return true;
            }
            steps += 1;
            cur = self.parent(c);
        }
        false
    }

    fn unlink(&mut self, child: usize) {
        if let Some(p) = self.parent(child) {
            if let Some(pc) = self.nodes.get_mut(p) {
                pc.children.retain(|&c| c != child);
            }
            if let Some(c) = self.nodes.get_mut(child) {
                c.parent = None;
            }
        }
    }

    /// Makes `parent` the parent of `child` unless that would form a loop.
    fn link(&mut self, parent: usize, child: usize) {
        if parent == child {
            return;
        }
        // A loop needs `child` above `parent`, and only a node with children
        // is above anything: a childless child (the usual case, a new
        // message) skips the walk.
        let has_children = self
            .nodes
            .get(child)
            .is_some_and(|c| !c.children.is_empty());
        if has_children && self.reaches(parent, child) {
            return;
        }
        self.unlink(child);
        if let Some(c) = self.nodes.get_mut(child) {
            c.parent = Some(parent);
        }
        if let Some(p) = self.nodes.get_mut(parent) {
            p.children.push(child);
        }
    }
}

/// Threads `messages` and returns every message exactly once, in display
/// order: threads newest-activity first, replies oldest first beneath their
/// parent (depth-first).
#[must_use]
#[allow(clippy::too_many_lines)] // one pass per JWZ step, kept together for review
pub fn thread(messages: &[ThreadInput]) -> Vec<ThreadRow> {
    let mut arena = Arena {
        nodes: Vec::with_capacity(messages.len() * 2),
        by_id: HashMap::with_capacity(messages.len() * 2),
    };

    // 1. A container per message, linked along its references.
    for (index, m) in messages.iter().enumerate() {
        let own = match m.message_id.as_deref().and_then(normalize) {
            Some(key)
                if arena
                    .by_id
                    .get(&key)
                    .and_then(|&i| arena.nodes.get(i))
                    .is_none_or(|c| c.message.is_none()) =>
            {
                arena.node(&key)
            }
            // Missing or duplicate Message-ID: a container of its own.
            _ => {
                arena.nodes.push(Container::default());
                arena.nodes.len() - 1
            }
        };
        if let Some(c) = arena.nodes.get_mut(own) {
            c.message = Some(index);
        }

        let mut refs: Vec<String> = m.references.iter().filter_map(|r| normalize(r)).collect();
        if let Some(irt) = m.in_reply_to.as_deref().and_then(normalize) {
            if refs.last() != Some(&irt) {
                refs.push(irt);
            }
        }
        let skip = refs.len().saturating_sub(MAX_REFERENCES);
        let mut prev: Option<usize> = None;
        for r in refs.iter().skip(skip) {
            let node = arena.node(r);
            if let Some(p) = prev {
                // Only fill in missing links; never re-parent along references.
                if arena.parent(node).is_none() {
                    arena.link(p, node);
                }
            }
            prev = Some(node);
        }
        // The message's own parent is its last reference (this may re-parent).
        match prev {
            Some(p) => arena.link(p, own),
            None => arena.unlink(own),
        }
    }

    // 2. Pre-order rows, with empty containers (referenced but not present)
    //    removed: their children move up a level.
    let date = |i: usize| -> i64 {
        arena
            .nodes
            .get(i)
            .and_then(|c| c.message)
            .and_then(|m| messages.get(m))
            .and_then(|m| m.date)
            .unwrap_or(i64::MIN)
    };

    // Latest date per subtree (post-order, iterative).
    let n = arena.nodes.len();
    let mut latest: Vec<i64> = (0..n).map(date).collect();
    let roots: Vec<usize> = (0..n).filter(|&i| arena.parent(i).is_none()).collect();
    let mut order = Vec::with_capacity(n);
    let mut stack: Vec<usize> = roots.clone();
    while let Some(i) = stack.pop() {
        order.push(i);
        if let Some(c) = arena.nodes.get(i) {
            stack.extend(c.children.iter().copied());
        }
    }
    for &i in order.iter().rev() {
        if let Some(p) = arena.parent(i) {
            let li = latest.get(i).copied().unwrap_or(i64::MIN);
            if let Some(lp) = latest.get_mut(p) {
                *lp = (*lp).max(li);
            }
        }
    }

    // Real (non-empty) children of a container, empty ones flattened, oldest first.
    let real_children = |i: usize| -> Vec<usize> {
        let mut out = Vec::new();
        let mut pending: Vec<usize> = arena
            .nodes
            .get(i)
            .map(|c| c.children.clone())
            .unwrap_or_default();
        while let Some(c) = pending.pop() {
            match arena.nodes.get(c) {
                Some(node) if node.message.is_some() => out.push(c),
                Some(node) => pending.extend(node.children.iter().copied()),
                None => {}
            }
        }
        out.sort_by_key(|&c| (date(c), c));
        out
    };

    // Each root (empty roots flattened) is a thread; an empty root's oldest
    // real descendant leads and the others hang beneath it.
    let mut threads: Vec<(i64, usize, Vec<usize>)> = Vec::new();
    for &r in &roots {
        let latest_r = latest.get(r).copied().unwrap_or(i64::MIN);
        if arena.nodes.get(r).is_some_and(|c| c.message.is_some()) {
            threads.push((latest_r, r, Vec::new()));
        } else {
            let kids = real_children(r);
            if let Some((&lead, rest)) = kids.split_first() {
                threads.push((latest_r, lead, rest.to_vec()));
            }
        }
    }
    threads.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));

    let message_id = |i: usize| -> Option<i64> {
        arena
            .nodes
            .get(i)
            .and_then(|c| c.message)
            .and_then(|m| messages.get(m))
            .map(|m| m.id)
    };
    let mut rows = Vec::with_capacity(messages.len());
    for (_, lead, adopted) in threads {
        let Some(thread_id) = message_id(lead) else {
            continue;
        };
        // (container, depth); children pushed newest first so oldest pops first.
        let mut stack: Vec<(usize, u32)> = Vec::new();
        let mut first = real_children(lead);
        first.extend(adopted);
        first.sort_by_key(|&c| (date(c), c));
        rows.push(ThreadRow {
            id: thread_id,
            depth: 0,
            thread_id,
        });
        stack.extend(first.into_iter().rev().map(|c| (c, 1)));
        while let Some((c, depth)) = stack.pop() {
            if let Some(id) = message_id(c) {
                rows.push(ThreadRow {
                    id,
                    depth: depth.min(MAX_DEPTH),
                    thread_id,
                });
            }
            let next = depth.saturating_add(1);
            stack.extend(real_children(c).into_iter().rev().map(|k| (k, next)));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap
    )]
    use super::*;

    fn msg(id: i64, mid: Option<&str>, refs: &[&str], date: i64) -> ThreadInput {
        ThreadInput {
            id,
            message_id: mid.map(str::to_owned),
            in_reply_to: None,
            references: refs.iter().map(|s| (*s).to_owned()).collect(),
            date: Some(date),
        }
    }

    fn shape(rows: &[ThreadRow]) -> Vec<(i64, u32)> {
        rows.iter().map(|r| (r.id, r.depth)).collect()
    }

    #[test]
    fn replies_nest_under_parents_and_threads_sort_by_latest_activity() {
        let rows = thread(&[
            msg(1, Some("<a@x>"), &[], 10),
            msg(2, Some("<b@x>"), &["<a@x>"], 20),
            msg(3, Some("<c@x>"), &["<a@x>", "<b@x>"], 30),
            msg(4, Some("<d@x>"), &["<a@x>"], 25),
            msg(5, Some("<e@x>"), &[], 28),
        ]);
        // Thread 1 has activity at 30, newer than 5 (28).
        assert_eq!(shape(&rows), [(1, 0), (2, 1), (3, 2), (4, 1), (5, 0)]);
        assert!(rows[..4].iter().all(|r| r.thread_id == 1));
        assert_eq!(rows[4].thread_id, 5);
    }

    #[test]
    fn in_reply_to_alone_and_missing_parents_group_siblings() {
        let mut reply = msg(2, Some("<r1@x>"), &[], 20);
        reply.in_reply_to = Some("<sent-by-me@x>".into());
        let mut reply2 = msg(3, Some("<r2@x>"), &[], 30);
        reply2.in_reply_to = Some("<sent-by-me@x>".into());
        // The parent is not in this mailbox: the oldest reply leads.
        assert_eq!(shape(&thread(&[reply, reply2])), [(2, 0), (3, 1)]);
    }

    #[test]
    fn hostile_loops_duplicates_and_self_references_terminate() {
        let rows = thread(&[
            msg(1, Some("<a@x>"), &["<b@x>"], 1),
            msg(2, Some("<b@x>"), &["<a@x>"], 2),
            msg(3, Some("<c@x>"), &["<c@x>"], 3),
            msg(4, Some("<a@x>"), &[], 4), // duplicate Message-ID
            msg(5, None, &["<a@x>"], 5),
            msg(6, Some("<>"), &["", "<>"], 6),
        ]);
        let mut ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6], "every message exactly once");
    }

    #[test]
    fn very_deep_chains_do_not_recurse_and_depth_is_capped() {
        let n = 20_000;
        let ids: Vec<String> = (0..n).map(|i| format!("<m{i}@x>")).collect();
        let msgs: Vec<ThreadInput> = (0..n)
            .map(|i| ThreadInput {
                id: i64::from(i),
                message_id: Some(ids[i as usize].clone()),
                in_reply_to: (i > 0).then(|| ids[i as usize - 1].clone()),
                references: Vec::new(),
                date: Some(i64::from(i)),
            })
            .collect();
        let rows = thread(&msgs);
        assert_eq!(rows.len(), n as usize);
        assert_eq!(rows[0].id, 0);
        assert_eq!(rows.last().unwrap().depth, MAX_DEPTH);
        // A huge References header only counts its last MAX_REFERENCES.
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let big = msg(99_999, Some("<big@x>"), &refs, 1);
        assert_eq!(thread(&[big]).len(), 1);
    }

    /// Phase 8 (fuzz/DoS review): reply chains a hostile sender can build
    /// cost linear time, not quadratic. Before the fix a 100k-deep chain took
    /// ~14 s in release (each link walked the whole chain to check for a
    /// loop); the shapes below each finish in well under a second.
    #[test]
    fn hostile_deep_chains_thread_in_linear_time() {
        let n: i64 = 60_000;
        // 1. A plain chain, in order.
        let chain: Vec<ThreadInput> = (0..n)
            .map(|i| ThreadInput {
                id: i,
                message_id: Some(format!("c{i}@x")),
                in_reply_to: (i > 0).then(|| format!("c{}@x", i - 1)),
                references: Vec::new(),
                date: Some(i),
            })
            .collect();
        // 2. Placeholders with children (replies arrive first), each then
        //    attached under the deepest message of a long chain: every link
        //    needs the loop check.
        let deep = 20_000;
        let mut adv: Vec<ThreadInput> = (0..deep)
            .map(|i| ThreadInput {
                id: i,
                message_id: Some(format!("a{i}@x")),
                in_reply_to: (i > 0).then(|| format!("a{}@x", i - 1)),
                references: Vec::new(),
                date: Some(i),
            })
            .collect();
        let k = 20_000;
        adv.extend((0..k).map(|j| ThreadInput {
            id: deep + j,
            message_id: Some(format!("kid{j}@x")),
            in_reply_to: Some(format!("hub{j}@x")),
            references: Vec::new(),
            date: Some(deep + j),
        }));
        adv.extend((0..k).map(|j| ThreadInput {
            id: deep + k + j,
            message_id: Some(format!("hub{j}@x")),
            in_reply_to: Some(format!("a{}@x", deep - 1)),
            references: Vec::new(),
            date: Some(deep + k + j),
        }));
        for (name, input) in [("chain", &chain), ("placeholders", &adv)] {
            let start = std::time::Instant::now();
            let rows = thread(input);
            let took = start.elapsed();
            assert_eq!(rows.len(), input.len(), "{name}");
            // Debug builds included; quadratic behaviour took minutes here.
            assert!(took < std::time::Duration::from_secs(5), "{name}: {took:?}");
        }
        // The plain chain still threads as one thread.
        let rows = thread(&chain);
        assert!(rows.iter().all(|r| r.thread_id == rows[0].thread_id));
    }
}
