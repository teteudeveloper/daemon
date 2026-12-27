use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use daemon_domain::{model::ChatMessage, text::fold};

const MAX_EXCHANGES: usize = 6;
const MAX_LETTERS: usize = 5_000;
const MAX_KEPT: usize = 12_000;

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

    pub fn add(&mut self, exchange: Vec<ChatMessage>, now: Instant) {
        self.last = Some(now);
        self.exchanges.push_back(exchange);
        while self.exchanges.len() > 1
            && self
                .exchanges
                .iter()
                .map(|exchange| letters(exchange))
                .sum::<usize>()
                > MAX_KEPT
        {
            self.exchanges.pop_front();
        }
    }

    pub fn touch(&mut self, now: Instant) {
        self.last = Some(now);
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        let mut left = MAX_LETTERS;
        let recent = self
            .exchanges
            .iter()
            .rev()
            .take(MAX_EXCHANGES)
            .enumerate()
            .take_while(|(index, exchange)| {
                let size = letters(exchange);
                let fits = size <= left || *index == 0;
                left = left.saturating_sub(size);
                fits
            })
            .count();
        self.exchanges
            .iter()
            .skip(self.exchanges.len() - recent)
            .flatten()
            .cloned()
            .collect()
    }

    pub fn ends_at(&self) -> Option<Instant> {
        self.last.map(|last| last + self.idle)
    }

    pub fn take(&mut self) -> Vec<ChatMessage> {
        self.last = None;
        self.exchanges.drain(..).flatten().collect()
    }

    pub fn forget_last(&mut self) -> bool {
        self.exchanges.pop_back().is_some()
    }

    pub fn forget(&mut self, text: &str) {
        let text = fold(text);
        self.exchanges.retain(|exchange| {
            !exchange.iter().any(|message| match message {
                ChatMessage::User(said) | ChatMessage::Assistant { text: said, .. } => {
                    fold(said).contains(&text)
                }
                _ => false,
            })
        });
    }
}

fn letters(exchange: &[ChatMessage]) -> usize {
    exchange
        .iter()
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
    fn it_ends_after_a_while() {
        let start = Instant::now();
        let idle = Duration::from_secs(600);
        let mut history = History::new(idle);
        assert_eq!(history.ends_at(), None);
        history.add(exchange("um"), start);
        assert_eq!(history.ends_at(), Some(start + idle));
        assert_eq!(history.take().len(), 2);
        assert_eq!(history.ends_at(), None);
        assert!(history.messages().is_empty());
    }

    #[test]
    fn the_model_gets_the_most_recent_and_whole() {
        let now = Instant::now();
        let mut history = History::new(Duration::from_secs(600));
        for index in 0..10 {
            history.add(exchange(&index.to_string()), now);
        }
        let messages = history.messages();
        assert_eq!(messages.len(), MAX_EXCHANGES * 2);
        assert_eq!(messages[0], ChatMessage::User("4".to_owned()));

        history.add(exchange(&"a".repeat(MAX_LETTERS)), now);
        assert_eq!(history.messages().len(), 2);
        assert_eq!(history.take().len(), 22);
    }

    #[test]
    fn a_text_can_be_forgotten() {
        let mut history = History::new(Duration::from_secs(600));
        history.add(exchange("Moro em Recife."), Instant::now());
        history.add(exchange("oi"), Instant::now());
        history.forget("moro em recife");
        assert_eq!(history.messages().len(), 2);
        assert!(history.forget_last());
        assert!(!history.forget_last());
    }
}
