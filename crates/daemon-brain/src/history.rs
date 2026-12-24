//! What was said recently, so that "abre ele" can be understood.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use daemon_domain::model::ChatMessage;

/// Together they must leave room, in the model's context, for the instructions
/// and for the current request.
const MAX_EXCHANGES: usize = 6;
const MAX_LETTERS: usize = 5_000;

/// Kept only in memory, and forgotten after some time without a conversation.
#[derive(Debug)]
pub struct History {
    exchanges: VecDeque<Vec<ChatMessage>>,
    idle: Duration,
    last: Option<Instant>,
}

impl History {
    pub fn new(idle: Duration) -> Self {
        Self {
            exchanges: VecDeque::new(),
            idle,
            last: None,
        }
    }

    /// Adds a request with everything that answered it. They leave together,
    /// or the model would see results of calls it did not make.
    pub fn add(&mut self, exchange: Vec<ChatMessage>, now: Instant) {
        self.expire(now);
        self.last = Some(now);
        self.exchanges.push_back(exchange);
        while self.exchanges.len() > MAX_EXCHANGES
            || (self.exchanges.len() > 1 && self.letters() > MAX_LETTERS)
        {
            self.exchanges.pop_front();
        }
    }

    pub fn messages(&mut self, now: Instant) -> Vec<ChatMessage> {
        self.expire(now);
        self.exchanges.iter().flatten().cloned().collect()
    }

    fn expire(&mut self, now: Instant) {
        if self.last.is_some_and(|last| now >= last + self.idle) {
            self.exchanges.clear();
            self.last = None;
        }
    }

    fn letters(&self) -> usize {
        self.exchanges
            .iter()
            .flatten()
            .map(|message| match message {
                ChatMessage::System(text) | ChatMessage::User(text) => text.len(),
                ChatMessage::Assistant { text, tool_calls } => {
                    let calls: usize = tool_calls
                        .iter()
                        .map(|call| call.args.to_string().len() + call.tool.len())
                        .sum();
                    text.len() + calls
                }
                ChatMessage::ToolResult { data, .. } => data.to_string().len(),
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(text: &str) -> Vec<ChatMessage> {
        vec![
            ChatMessage::User(text.to_owned()),
            ChatMessage::Assistant {
                text: "certo".to_owned(),
                tool_calls: Vec::new(),
            },
        ]
    }

    #[test]
    fn it_is_forgotten_after_a_while() {
        let start = Instant::now();
        let mut history = History::new(Duration::from_secs(600));
        history.add(exchange("um"), start);
        assert_eq!(history.messages(start + Duration::from_secs(599)).len(), 2);
        assert!(
            history
                .messages(start + Duration::from_secs(600))
                .is_empty()
        );
    }

    #[test]
    fn the_oldest_leaves_first_and_whole() {
        let now = Instant::now();
        let mut history = History::new(Duration::from_secs(600));
        for index in 0..10 {
            history.add(exchange(&index.to_string()), now);
        }
        let messages = history.messages(now);
        assert_eq!(messages.len(), MAX_EXCHANGES * 2);
        assert_eq!(messages[0], ChatMessage::User("4".to_owned()));

        history.add(exchange(&"a".repeat(MAX_LETTERS)), now);
        assert_eq!(history.messages(now).len(), 2);
    }
}
