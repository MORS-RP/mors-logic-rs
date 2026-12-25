//! A Thompson machine for patterns whose UTF-8 byte automaton would be too
//! large. Each Unicode class is stored once even under a counted repetition.
//! The translator has already removed captures and restricted assertions.
use regex_syntax::hir::{Class, Hir, HirKind, Look};
use std::collections::HashMap;

type Pc = usize;
enum State {
    Accept,
    Split(Pc, Pc),
    Assert(Look, Pc),
    Literal(char, Pc),
    Set(usize, Pc),
}

#[derive(Default)]
pub(crate) struct Machine {
    states: Vec<State>,
    sets: Vec<Class>,
    start: Pc,
}

impl Machine {
    pub fn compile(pattern: &str) -> Option<Self> {
        let hir = regex_syntax::ParserBuilder::new()
            .nest_limit(3000)
            .build()
            .parse(pattern)
            .ok()?;
        let mut machine = Self::default();
        let end = machine.add(State::Accept);
        machine.start = machine.emit(&hir, end, &mut HashMap::new());
        Some(machine)
    }

    fn add(&mut self, state: State) -> Pc {
        let id = self.states.len();
        self.states.push(state);
        id
    }

    // Compile backwards from the continuation. Branch priority and laziness
    // have no observable effect on a boolean test without captures.
    fn emit(&mut self, h: &Hir, mut next: Pc, classes: &mut HashMap<*const Class, usize>) -> Pc {
        match h.kind() {
            HirKind::Empty => next,
            HirKind::Literal(l) => {
                let text = std::str::from_utf8(&l.0).expect("translated literals use UTF-8");
                for c in text.chars().rev() {
                    next = self.add(State::Literal(c, next));
                }
                next
            }
            HirKind::Look(look) => self.add(State::Assert(*look, next)),
            HirKind::Class(class) => {
                // The HIR remains immutable until construction completes.
                let index = *classes.entry(std::ptr::from_ref(class)).or_insert_with(|| {
                    self.sets.push(class.clone());
                    self.sets.len() - 1
                });
                self.add(State::Set(index, next))
            }
            HirKind::Concat(parts) => {
                for part in parts.iter().rev() {
                    next = self.emit(part, next, classes)
                }
                next
            }
            HirKind::Alternation(parts) => {
                let mut start = self.emit(&parts[0], next, classes);
                for part in &parts[1..] {
                    let alternative = self.emit(part, next, classes);
                    start = self.add(State::Split(start, alternative));
                }
                start
            }
            HirKind::Capture(capture) => self.emit(&capture.sub, next, classes),
            HirKind::Repetition(rep) => {
                if let Some(max) = rep.max {
                    for _ in rep.min..max {
                        let more = self.emit(&rep.sub, next, classes);
                        next = self.add(State::Split(more, next));
                    }
                } else {
                    let loop_head = self.add(State::Accept);
                    let more = self.emit(&rep.sub, loop_head, classes);
                    self.states[loop_head] = State::Split(more, next);
                    next = loop_head;
                }
                for _ in 0..rep.min {
                    next = self.emit(&rep.sub, next, classes)
                }
                next
            }
        }
    }

    pub fn is_match(&self, text: &str) -> bool {
        let mut visited = vec![usize::MAX; self.states.len()];
        let (mut current, mut next) = (vec![], vec![]);
        let mut prev = None;
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        for (i, c) in text.chars().map(Some).chain([None]).enumerate() {
            let boundary = prev.is_some_and(word) != c.is_some_and(word);
            current.push(self.start);
            while let Some(pc) = current.pop() {
                if visited[pc] == i {
                    continue;
                }
                visited[pc] = i;
                match self.states[pc] {
                    State::Accept => return true,
                    State::Split(a, b) => current.extend([a, b]),
                    State::Literal(ch, to) => {
                        if c == Some(ch) {
                            next.push(to)
                        }
                    }
                    State::Set(id, to) => {
                        if c.is_some_and(|ch| contains(&self.sets[id], ch)) {
                            next.push(to)
                        }
                    }
                    State::Assert(look, to) => {
                        let ok = match look {
                            Look::Start => i == 0,
                            Look::End => c.is_none(),
                            Look::WordAscii => boundary,
                            Look::WordAsciiNegate => !boundary,
                            _ => unreachable!("assertion not generated by the translator"),
                        };
                        if ok {
                            current.push(to)
                        }
                    }
                }
            }
            prev = c;
            std::mem::swap(&mut current, &mut next);
        }
        false
    }
}

fn contains(class: &Class, c: char) -> bool {
    match class {
        Class::Unicode(set) => {
            let ranges = set.ranges();
            let i = ranges.partition_point(|r| r.end() < c);
            ranges.get(i).is_some_and(|r| r.start() <= c)
        }
        Class::Bytes(set) => {
            c.is_ascii()
                && set
                    .iter()
                    .any(|r| (r.start()..=r.end()).contains(&(c as u8)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_engines_agree_on_translated_constructs() {
        for p in [
            r"^(?:a|π){1,4}$",
            r"\p{Letter}{2,}",
            r"^(?:xy)?[0-9]+$",
            r"(?-u:\b)[a-z]+(?-u:\B)",
            r"(?:a?|b)*c$",
            r"^$",
            "(?:😀|abc)",
        ] {
            let fast = regex::Regex::new(p).unwrap();
            let machine = Machine::compile(p).unwrap();
            for text in [
                "", "πaπaa", "πaπa", "xyz", "x", "xy33", "éab", "a\n", "bc", "😀", "z😀a",
            ] {
                assert_eq!(
                    fast.is_match(text),
                    machine.is_match(text),
                    "{p} on {text:?}"
                );
            }
        }
    }
}
