//! What the turns of an agent cost, in tokens, as its harness reports it.

use serde::{Deserialize, Serialize};

/// The tokens of **one turn**: from the message that starts it to the moment the agent waits
/// again. A harness that counts since the beginning of the conversation converts its figures
/// before it reports them. What each one leaves out is said in the docs of its module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Everything the model read, what came from a cache included.
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// The part of `input_tokens` read from a cache. `None`: the harness does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
}

impl TokenUsage {
    /// `None` when nothing was counted: a turn costs something, so zeros mean "unknown".
    pub fn counted(self) -> Option<Self> {
        (self.input_tokens > 0 || self.output_tokens > 0).then_some(self)
    }

    /// Both together. The cached part is known as soon as one of them says it.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_add(other.input_tokens),
            output_tokens: self.output_tokens.saturating_add(other.output_tokens),
            cached_input_tokens: match (self.cached_input_tokens, other.cached_input_tokens) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_adds_up_and_zeros_are_unknown() {
        let turn = |input_tokens, output_tokens, cached_input_tokens| TokenUsage {
            input_tokens,
            output_tokens,
            cached_input_tokens,
        };
        assert_eq!(turn(0, 0, Some(0)).counted(), None);
        assert_eq!(turn(1, 0, None).counted(), Some(turn(1, 0, None)));
        assert_eq!(
            turn(10, 1, None).plus(turn(5, 2, Some(4))),
            turn(15, 3, Some(4))
        );
        let written = serde_json::to_string(&turn(1, 2, None)).unwrap();
        assert_eq!(written, r#"{"input_tokens":1,"output_tokens":2}"#);
    }
}
