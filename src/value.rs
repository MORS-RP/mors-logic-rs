use super::Store;
use serde_json::{Value as Json, json};
use std::sync::Arc;

/// Immutable snapshots keep reads and trace entries cheap, including during loops.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(Arc<str>),
    List(Arc<Vec<Value>>),
    Map(Arc<Store>),
}
use Value::*;

impl From<Json> for Value {
    fn from(v: Json) -> Self {
        match v {
            Json::Null => Null,
            Json::Bool(b) => Bool(b),
            Json::Number(n) => Num(n.as_f64().unwrap()),
            Json::String(s) => Str(s.into()),
            Json::Array(a) => Self::list(a.into_iter().map(Self::from)),
            Json::Object(m) => Map(Arc::new(
                m.into_iter().map(|(k, v)| (k, v.into())).collect(),
            )),
        }
    }
}

pub(crate) fn keys(m: &Store) -> Vec<&String> {
    let mut keys: Vec<_> = m.keys().collect();
    keys.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    keys
}

impl Value {
    // A counter for container edges is independent of expression and block
    // depth. Stop at the first excess level even for very deep host data.
    pub(crate) fn fits_depth(&self, remaining: usize) -> bool {
        match self {
            List(items) => remaining > 0 && items.iter().all(|v| v.fits_depth(remaining - 1)),
            Map(map) => remaining > 0 && map.values().all(|v| v.fits_depth(remaining - 1)),
            _ => true,
        }
    }

    pub fn json(&self) -> Json {
        match self {
            Null => Json::Null,
            Bool(b) => json!(b),
            Num(n) => json!(n),
            Str(s) => json!(s.as_ref()),
            List(a) => Json::Array(a.iter().map(Value::json).collect()),
            Map(m) => Json::Object(m.iter().map(|(k, v)| (k.clone(), v.json())).collect()),
        }
    }
    pub(crate) fn empty_map() -> Self {
        Map(Arc::new(Store::new()))
    }
    pub(crate) fn list(iter: impl IntoIterator<Item = Value>) -> Self {
        List(Arc::new(iter.into_iter().collect()))
    }
    pub(crate) fn string(&self) -> Option<&str> {
        if let Str(s) = self { Some(s) } else { None }
    }
    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Num(n) => Some(*n),
            Str(s) => {
                let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
                let valid = |p: &str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit());
                let (head, tail) = digits.split_once('.').unzip();
                if !valid(head.unwrap_or(digits)) || tail.is_some_and(|p| !valid(p)) {
                    return None;
                }
                s.parse::<f64>().ok().filter(|n| n.is_finite())
            }
            _ => None,
        }
    }
    pub(crate) fn integer(&self) -> Option<f64> {
        self.number().filter(|n| n.fract() == 0.)
    }
    pub fn truthy(&self) -> bool {
        match self {
            Null => false,
            Bool(b) => *b,
            Num(n) => *n != 0.,
            Str(s) => !s.is_empty() && &**s != "0" && !s.eq_ignore_ascii_case("false"),
            List(a) => !a.is_empty(),
            Map(m) => !m.is_empty(),
        }
    }
    pub fn equals(&self, other: &Value) -> bool {
        let mut pending = vec![(self, other)];
        while let Some((a, b)) = pending.pop() {
            match (a, b) {
                (List(l), List(r)) => {
                    if l.len() != r.len() {
                        return false;
                    }
                    if !Arc::ptr_eq(l, r) {
                        pending.extend(l.iter().zip(r.iter()))
                    }
                }
                (Map(l), Map(r)) => {
                    if l.len() != r.len() {
                        return false;
                    }
                    if Arc::ptr_eq(l, r) {
                        continue;
                    }
                    for (k, v) in l.iter() {
                        let Some(w) = r.get(k) else { return false };
                        pending.push((v, w));
                    }
                }
                _ => match (a.number(), b.number()) {
                    (Some(x), Some(y)) if x != y => return false,
                    (Some(_), Some(_)) => {}
                    _ if a != b => return false,
                    _ => {}
                },
            }
        }
        true
    }
    pub(crate) fn work(&self) -> usize {
        let mut todo = vec![self];
        let mut total = 0;
        while let Some(v) = todo.pop() {
            match v {
                List(l) => todo.extend(l.iter()),
                Map(m) => {
                    for (k, v) in m.iter() {
                        total += k.encode_utf16().count();
                        todo.push(v)
                    }
                }
                Str(s) => total += s.encode_utf16().count(),
                _ => total += 1,
            }
        }
        total
    }

    pub fn output(&self) -> String {
        let mut out = String::new();
        self.render(&mut out, false, usize::MAX).unwrap();
        out
    }

    // The limit on syntax nesting doesn't bound values built across iterations.
    // Keep an explicit traversal stack and stop as soon as the buffer is full.
    pub(crate) fn render(&self, out: &mut String, canonical: bool, max: usize) -> Result<(), ()> {
        enum Piece<'a> {
            Item(&'a Value, bool),
            Items(&'a [Value], bool),
            Fields(&'a Store, std::vec::IntoIter<&'a String>),
        }
        use Piece::*;
        let mut append = |s: &str| {
            if s.len() > max.saturating_sub(out.len()) {
                return Err(());
            }
            out.push_str(s);
            Ok(())
        };
        let mut stack = vec![Item(self, canonical)];
        while let Some(piece) = stack.pop() {
            match piece {
                Item(mut value, canonical) => {
                    // A singleton list adds no punctuation in text mode.
                    if !canonical {
                        while let List(l) = value {
                            if l.len() != 1 {
                                break;
                            }
                            value = &l[0];
                        }
                    }
                    match value {
                        Null => {
                            if canonical {
                                append("null")?
                            }
                        }
                        Bool(b) => append(if *b { "true" } else { "false" })?,
                        Num(n) => append(&decimal(*n))?,
                        Str(s) if canonical => append(&serde_json::to_string(&**s).unwrap())?,
                        Str(s) => append(s)?,
                        List(l) => {
                            if canonical {
                                append("[")?
                            }
                            if let Some((head, tail)) = l.split_first() {
                                stack.push(Items(tail, canonical));
                                stack.push(Item(head, canonical));
                            } else if canonical {
                                append("]")?
                            }
                        }
                        Map(m) => {
                            append("{")?;
                            stack.push(Fields(m, keys(m).into_iter()));
                        }
                    }
                }
                Items(rest, canonical) => {
                    if let Some((head, tail)) = rest.split_first() {
                        append(if canonical { "," } else { ", " })?;
                        stack.push(Items(tail, canonical));
                        stack.push(Item(head, canonical));
                    } else if canonical {
                        append("]")?
                    }
                }
                Fields(map, mut fields) => {
                    let first = fields.len() == map.len();
                    if let Some(k) = fields.next() {
                        if !first {
                            append(",")?
                        }
                        append(&serde_json::to_string(k).unwrap())?;
                        append(":")?;
                        stack.push(Fields(map, fields));
                        stack.push(Item(&map[k], true));
                    } else {
                        append("}")?
                    }
                }
            }
        }
        Ok(())
    }
}

// Release only uniquely owned subtrees. Empty the container first so the
// automatic drop of each popped value never recurses through its children.
impl Drop for Value {
    fn drop(&mut self) {
        fn detach(v: &mut Value, pending: &mut Vec<Value>) {
            match v {
                List(l) => {
                    if let Some(items) = Arc::get_mut(l) {
                        pending.append(items);
                    }
                }
                Map(m) => {
                    if let Some(fields) = Arc::get_mut(m) {
                        pending.extend(std::mem::take(fields).into_values());
                    }
                }
                _ => {}
            }
        }
        let mut pending = Vec::new();
        detach(self, &mut pending);
        while let Some(mut item) = pending.pop() {
            detach(&mut item, &mut pending);
        }
    }
}

// Use JSON's shortest round-tripping significand, with ECMAScript's cutovers.
fn decimal(n: f64) -> String {
    if n == 0. {
        return "0".into();
    }
    if n.fract() == 0. && n.abs() < 9007199254740992. {
        return (n as i64).to_string();
    }
    let raw = serde_json::to_string(&n.abs()).unwrap();
    let (mantissa, exp) = raw
        .split_once('e')
        .map_or((raw.as_str(), 0), |(m, e)| (m, e.parse::<i32>().unwrap()));
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits = mantissa.replace('.', "");
    let sig = digits.trim_start_matches('0');
    let place = point + exp - (digits.len() - sig.len()) as i32;
    let sig = sig.trim_end_matches('0');
    let mut s = if n < 0. {
        "-".to_owned()
    } else {
        String::new()
    };
    if !(-5..=21).contains(&place) {
        s.push_str(&sig[..1]);
        if sig.len() > 1 {
            s.push('.');
            s.push_str(&sig[1..])
        }
        s.push_str(&format!("e{:+}", place - 1));
    } else if place <= 0 {
        s.push_str("0.");
        s.push_str(&"0".repeat((-place) as usize));
        s.push_str(sig);
    } else if place as usize >= sig.len() {
        s.push_str(sig);
        s.push_str(&"0".repeat(place as usize - sig.len()));
    } else {
        s.push_str(&sig[..place as usize]);
        s.push('.');
        s.push_str(&sig[place as usize..]);
    }
    s
}

// Every finite f64 has an exact decimal expansion with at most 1074 fractional
// places. Round those digits once, avoiding a rounded intermediate n * 10^d.
pub(crate) fn round(n: f64, digits: f64) -> f64 {
    if digits >= 324. || n == 0. {
        return n;
    }
    if digits < -309. {
        return 0.;
    }
    let exact = format!("{:.1074}", n.abs());
    let keep = exact.find('.').unwrap() as i32 + digits as i32;
    if keep < 0 {
        return 0.;
    }
    let mut a = exact.replace('.', "").into_bytes();
    let up = a[keep as usize] >= b'5';
    a.truncate(keep as usize);
    a.insert(0, b'0');
    if up {
        for c in a.iter_mut().rev() {
            if *c < b'9' {
                *c += 1;
                break;
            }
            *c = b'0';
        }
    }
    let significand = String::from_utf8(a).unwrap();
    format!("{significand}e{}", -(digits as i32))
        .parse::<f64>()
        .unwrap()
        .copysign(n)
}
