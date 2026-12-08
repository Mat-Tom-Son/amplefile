//! Normalize only completed per-turn measurements. Context window occupancy and
//! lifetime session totals are not per-turn billing.
use crate::Harness;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io, path::Path};

/// The latest context occupancy reported by the provider for this Chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatContextUsage {
    pub used: u64,
    pub capacity: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsage {
    pub provider: String,
    pub model_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_usd: Option<f64>,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Tokens {
    input: u64,
    output: u64,
}
impl Tokens {
    fn read(v: &Value, input: &str, output: &str) -> Option<Self> {
        Some(Self {
            input: v[input].as_u64()?,
            output: v[output].as_u64()?,
        })
    }
    fn add(self, rhs: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_add(rhs.input)?,
            output: self.output.checked_add(rhs.output)?,
        })
    }
    fn sub(self, rhs: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(rhs.input)?,
            output: self.output.checked_sub(rhs.output)?,
        })
    }
    fn include_input(mut self, v: &Value, key: &str) -> Option<Self> {
        if !v[key].is_null() {
            self.input = self.input.checked_add(v[key].as_u64()?)?;
        }
        Some(self)
    }
    fn finish(self, h: Harness, model: Option<&str>, amount: Option<f64>) -> Option<TurnUsage> {
        let model = model.filter(|m| !m.trim().is_empty() && m.encode_utf16().count() <= 200)?;
        Some(TurnUsage {
            provider: h.id().into(),
            model_id: model.into(),
            input_tokens: self.input,
            output_tokens: self.output,
            amount_usd: amount.filter(|n| n.is_finite() && *n >= 0.0),
        })
    }
}

#[derive(Default)]
pub(super) struct CodexUsage {
    previous: Option<Tokens>,
    turn: Tokens,
}
impl CodexUsage {
    pub fn observe(&mut self, usage: &Value) {
        let (Some(total), Some(last)) = (
            Tokens::read(&usage["total"], "inputTokens", "outputTokens"),
            Tokens::read(&usage["last"], "inputTokens", "outputTokens"),
        ) else {
            return;
        };
        let delta = self
            .previous
            .and_then(|prev| total.sub(prev))
            .unwrap_or(last);
        if let Some(sum) = self.turn.add(delta) {
            self.turn = sum;
        }
        self.previous = Some(total);
    }
    pub fn finish(self, model: Option<&str>) -> Option<TurnUsage> {
        if self.turn.input == 0 && self.turn.output == 0 {
            return None;
        }
        self.turn.finish(Harness::Codex, model, None)
    }
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
struct ClaudeMeter {
    input: u64,
    output: u64,
    usd: f64,
}
impl ClaudeMeter {
    fn delta(self, before: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(before.input)?,
            output: self.output.checked_sub(before.output)?,
            usd: (self.usd >= before.usd).then_some(self.usd - before.usd)?,
        })
    }
}
type Ledger = BTreeMap<String, ClaudeMeter>;
fn claude_ledger(v: &Value) -> Option<Ledger> {
    let models = v.as_object().filter(|m| !m.is_empty() && m.len() <= 64)?;
    models
        .iter()
        .map(|(name, m)| {
            let t = Tokens::read(m, "inputTokens", "outputTokens")?
                .include_input(m, "cacheReadInputTokens")?
                .include_input(m, "cacheCreationInputTokens")?;
            Some((
                name.clone(),
                ClaudeMeter {
                    input: t.input,
                    output: t.output,
                    usd: m["costUSD"]
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0.0)?,
                },
            ))
        })
        .collect()
}
fn ledger_delta(ledger: &Ledger, previous: Option<&Ledger>) -> Option<ClaudeMeter> {
    if previous.is_some_and(|p| p.keys().any(|k| !ledger.contains_key(k))) {
        return None;
    }
    ledger
        .iter()
        .try_fold(ClaudeMeter::default(), |sum, (name, m)| {
            let d = m.delta(
                previous
                    .and_then(|p| p.get(name))
                    .copied()
                    .unwrap_or_default(),
            )?;
            Some(ClaudeMeter {
                input: sum.input.checked_add(d.input)?,
                output: sum.output.checked_add(d.output)?,
                usd: sum.usd + d.usd,
            })
        })
}
pub(super) fn claude(
    root: &Path,
    result: &Value,
    model: Option<&str>,
    resumed: bool,
) -> io::Result<Option<TurnUsage>> {
    if result["local_command"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
    {
        return Ok(None);
    }
    let usage = &result["usage"];
    let Some(tokens) = Tokens::read(usage, "input_tokens", "output_tokens")
        .and_then(|u| u.include_input(usage, "cache_read_input_tokens"))
        .and_then(|u| u.include_input(usage, "cache_creation_input_tokens"))
    else {
        return Ok(None);
    };
    let mut cost = None;
    if let (Some(session), Some(ledger)) = (
        result["session_id"].as_str(),
        claude_ledger(&result["modelUsage"]),
    ) {
        let key = format!("{:x}", Sha256::digest(session.as_bytes()));
        let path = root.join("claude-ledgers").join(key);
        let previous = if resumed {
            match fs::read(&path) {
                Ok(b) => serde_json::from_slice::<Ledger>(&b).ok(),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let entire = ledger_delta(&ledger, None);
        // A resumed print process may restore the previous session's dollar ledger.
        // The root result always covers this invocation. If an imported ledger
        // has no known starting value, exact current-turn counters prove a reset.
        let known = if !resumed {
            entire
        } else if let Some(d) = previous
            .as_ref()
            .and_then(|p| ledger_delta(&ledger, Some(p)))
            .filter(|d| d.input >= tokens.input && d.output >= tokens.output)
        {
            Some(d)
        } else {
            entire.filter(|d| d.input == tokens.input && d.output == tokens.output)
        };
        cost = known.map(|v| v.usd);
        fs::create_dir_all(
            path.parent()
                .ok_or_else(|| crate::invalid("Missing usage journal folder."))?,
        )?;
        crate::store::atomic(&path, &serde_json::to_vec(&ledger)?)?;
    }
    Ok(tokens.finish(
        Harness::ClaudeCode,
        model.or_else(|| {
            result["modelUsage"]
                .as_object()?
                .keys()
                .next()
                .map(String::as_str)
        }),
        cost,
    ))
}

pub(super) fn antigravity(result: &Value, model: Option<&str>) -> Option<TurnUsage> {
    let usage = &result["usage"];
    Tokens::read(usage, "inputTokens", "outputTokens")?
        .include_input(usage, "cachedReadTokens")?
        .finish(Harness::Antigravity, model, None)
}

#[derive(Default)]
pub(super) struct PiUsage {
    totals: Tokens,
    amount: Option<f64>,
    model: Option<String>,
    messages: usize,
    incomplete: bool,
}
impl PiUsage {
    pub fn observe(&mut self, message: &Value) {
        let u = &message["usage"];
        let tokens = Tokens::read(u, "input", "output")
            .and_then(|v| v.include_input(u, "cacheRead"))
            .and_then(|v| v.include_input(u, "cacheWrite"))
            .and_then(|v| self.totals.add(v));
        if let Some(v) = tokens {
            self.totals = v
        } else {
            self.incomplete = true
        }
        let cost = u["cost"]["total"].as_f64().filter(|n| *n >= 0.0);
        self.amount = if self.messages == 0 {
            cost
        } else {
            self.amount.zip(cost).map(|(a, b)| a + b)
        };
        self.messages += 1;
        if let (Some(provider), Some(model)) =
            (message["provider"].as_str(), message["model"].as_str())
        {
            self.model = Some(format!("{provider}/{model}"));
        }
    }
    pub fn finish(self, model: Option<&str>) -> Option<TurnUsage> {
        if self.messages == 0 || self.incomplete {
            return None;
        }
        self.totals
            .finish(Harness::Pi, self.model.as_deref().or(model), self.amount)
    }
}
pub(super) fn accumulate(record: &mut Value, usage: &TurnUsage) {
    for (key, n) in [
        ("turns", 1),
        ("inputTokens", usage.input_tokens),
        ("outputTokens", usage.output_tokens),
    ] {
        record[key] = json!(record[key].as_u64().unwrap_or(0).saturating_add(n));
    }
    record["amountUsdComplete"] =
        json!(record["amountUsdComplete"] == true && usage.amount_usd.is_some());
    if let Some(n) = usage.amount_usd {
        record["amountUsd"] = json!(record["amountUsd"].as_f64().unwrap_or(0.0) + n);
    }
}
