//! Keeps responses within a token budget.

use std::fmt::{self, Display, Formatter};

use serde::Serialize;

use crate::error::Result;
use crate::input::Count;

/// Rough estimate; the real ratio depends on the model's tokenizer.
const BYTES_PER_TOKEN: usize = 3;

pub type TokenBudget = Count<300, 25_000, 1500>;

/// The leading items that fit a budget, serialized as a plain list.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct Fitted<T> {
    pub items: Vec<T>,
    #[serde(skip)]
    pub omitted: usize,
}

pub fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(BYTES_PER_TOKEN)
}

/// Stops at the first item that does not fit, so a weaker match never replaces a better one.
pub fn fit<T: Serialize>(mut items: Vec<T>, budget: TokenBudget) -> Result<Fitted<T>> {
    let mut left = budget.get() as usize;
    let mut kept = 0;
    for item in &items {
        let Some(rest) = left.checked_sub(estimate_tokens(&serde_json::to_string(item)?)) else { break };
        left = rest;
        kept += 1;
    }
    let omitted = items.len() - kept;
    items.truncate(kept);
    Ok(Fitted { items, omitted })
}

impl<T: Display> Display for Fitted<T> {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        self.items.iter().try_for_each(|item| writeln!(formatter, "{item}"))
    }
}

impl<T> Fitted<T> {
    pub fn note(&self) -> Option<String> {
        (self.omitted > 0)
            .then(|| format!("{} more left out by the token budget; narrow the query", self.omitted))
    }
}
