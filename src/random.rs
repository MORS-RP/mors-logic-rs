use crate::{
    Value::{self, *},
    eval::{Effect, Engine, Fault},
};

/// Parse a JSON seed without a lossy trip through f64.
pub fn parse_seed(s: &str) -> Option<u64> {
    if let Some(h) = s.strip_prefix("0x") {
        if h.len() > 16 || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(h, 16).ok()
    } else if s.bytes().all(|c| c.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

/// Return the kth raw SplitMix64 output and its upper 53 bits scaled to [0,1).
pub fn splitmix64(seed: u64, k: u64) -> (u64, f64) {
    let mut z = seed.wrapping_add(k.wrapping_add(1).wrapping_mul(0x9E3779B97F4A7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^= z >> 31;
    (z, (z >> 11) as f64 / 9007199254740992.)
}

fn dice(s: &str) -> Option<(u32, u32, i32)> {
    fn number(s: &str) -> Option<u32> {
        if !s.bytes().all(|d| d.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    }
    let (n, d) = s.split_once('d')?;
    let count = if n.is_empty() { 1 } else { number(n)? };
    let (faces, offset) = d.split_at(d.find(['+', '-']).unwrap_or(d.len()));
    let faces = number(faces)?;
    let modifier = if offset.is_empty() {
        0
    } else {
        offset.parse::<i32>().ok()?
    };
    if !(1..=100).contains(&count)
        || !(1..=1000).contains(&faces)
        || !(-1000..=1000).contains(&modifier)
    {
        return None;
    }
    Some((count, faces, modifier))
}

impl Engine<'_> {
    fn draw(&mut self, function: &'static str, choose: impl FnOnce(f64) -> Value) -> Effect<Value> {
        let index = self.scope.draws;
        if index >= crate::MAX_COUNT {
            return Err(Fault::Limit("draws"));
        }
        let (_, u) = splitmix64(self.scope.seed, index as u64);
        self.scope.draws += 1;
        let result = choose(u);
        self.trace.draws.push(crate::Draw {
            pos: self.position(),
            index,
            function,
            u,
            result: result.clone(),
        });
        Ok(result)
    }

    pub fn random(&mut self, name: &str, a: &[Value]) -> Effect<Value> {
        if name == "pick" && self.scope.picks.is_none() {
            self.trace.unsupported = true;
        }
        match (name, a) {
            ("random", args) => {
                let options = if let [List(l)] = args {
                    l.as_slice()
                } else {
                    args
                };
                if options.is_empty() {
                    return Err(Fault::Type);
                }
                self.draw("random", |u| {
                    options[(u * options.len() as f64) as usize].clone()
                })
            }
            ("randint", [l, h]) => {
                let lo = l.integer().ok_or(Fault::Type)?;
                let hi = h.integer().ok_or(Fault::Type)?;
                let width = hi - lo + 1.;
                if lo > hi || !width.is_finite() {
                    return Err(Fault::Type);
                }
                self.draw("randint", |u| Num(lo + (u * width).floor()))
            }
            ("weighted", [List(list), List(weights)]) if list.len() == weights.len() => {
                let mut sums = Vec::with_capacity(weights.len());
                let mut total = 0.;
                let mut last = 0;
                for (i, w) in weights.iter().enumerate() {
                    let n = w.number().filter(|n| *n >= 0.).ok_or(Fault::Type)?;
                    if n > 0. {
                        last = i
                    }
                    total += n;
                    sums.push(total);
                }
                if total == 0. || !total.is_finite() {
                    return Err(Fault::Type);
                }
                self.draw("weighted", |u| {
                    list[sums.partition_point(|s| *s <= u * total).min(last)].clone()
                })
            }
            ("roll", [Str(s)]) => {
                let (count, faces, modifier) = dice(s).ok_or(Fault::Type)?;
                let mut sum = modifier as f64;
                for _ in 0..count {
                    if let Num(n) = self.draw("roll", |u| Num(1. + (u * faces as f64).floor()))? {
                        sum += n
                    }
                }
                Ok(Num(sum))
            }
            ("pick", [List(list), Str(key)]) if !list.is_empty() => {
                if let Some(v) = self.scope.picks.as_ref().and_then(|p| p.get(key.as_ref()))
                    && list.iter().any(|e| e.equals(v))
                {
                    // Keep the legacy raw path, but record its kind explicitly.
                    self.trace
                        .read_picks
                        .insert(self.trace.reads.len(), key.to_string());
                    self.trace.read_positions.push(self.position());
                    let quoted = serde_json::to_string(key.as_ref()).unwrap();
                    self.trace
                        .reads
                        .push((format!("picks[{quoted}]"), v.clone()));
                    return Ok(v.clone());
                }
                let v = self.draw("pick", |u| list[(u * list.len() as f64) as usize].clone())?;
                if let Some(picks) = &mut self.scope.picks {
                    picks.insert(key.to_string(), v.clone());
                    self.trace.picks.push((key.to_string(), v.clone()));
                }
                Ok(v)
            }
            _ => Err(Fault::Type),
        }
    }
}
