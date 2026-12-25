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
        match (self, other) {
            (List(a), List(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.equals(b))
            }
            (Map(a), Map(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|t| v.equals(t)))
            }
            _ => match (self.number(), other.number()) {
                (Some(a), Some(b)) => a == b,
                _ => self == other,
            },
        }
    }
    pub(crate) fn work(&self) -> usize {
        match self {
            List(a) => a.iter().map(Value::work).sum(),
            Map(m) => m
                .iter()
                .map(|(k, v)| k.encode_utf16().count() + v.work())
                .sum(),
            Str(s) => s.encode_utf16().count(),
            _ => 1,
        }
    }
    pub fn output(&self) -> String {
        let mut out = String::new();
        self.render(&mut out, false, usize::MAX).unwrap();
        out
    }
    // Bound the buffer while traversing shared trees, before allocating their full text.
    pub(crate) fn render(&self, out: &mut String, canonical: bool, max: usize) -> Result<(), ()> {
        fn append(out: &mut String, s: &str, max: usize) -> Result<(), ()> {
            if s.len() > max.saturating_sub(out.len()) {
                return Err(());
            }
            out.push_str(s);
            Ok(())
        }
        match self {
            Null => append(out, if canonical { "null" } else { "" }, max),
            Bool(b) => append(out, if *b { "true" } else { "false" }, max),
            Num(n) => append(out, &decimal(*n), max),
            Str(s) if canonical => append(out, &serde_json::to_string(&**s).unwrap(), max),
            Str(s) => append(out, s, max),
            List(a) => {
                if canonical {
                    append(out, "[", max)?
                }
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        append(out, if canonical { "," } else { ", " }, max)?
                    }
                    v.render(out, canonical, max)?;
                }
                if canonical {
                    append(out, "]", max)?
                }
                Ok(())
            }
            Map(m) => {
                append(out, "{", max)?;
                for (i, k) in keys(m).into_iter().enumerate() {
                    if i > 0 {
                        append(out, ",", max)?
                    }
                    append(out, &serde_json::to_string(k).unwrap(), max)?;
                    append(out, ":", max)?;
                    m[k].render(out, true, max)?;
                }
                append(out, "}", max)
            }
        }
    }
}

// Use JSON's shortest round-tripping significand, with ECMAScript's cutovers.
fn decimal(n: f64) -> String {
    if n == 0. {
        return "0".into();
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
