use std::collections::HashMap;

use serde::Deserialize;

const SPACE: char = '\u{2581}';
const BYTE_COST: f64 = -10.0;

#[derive(Debug, Deserialize)]
struct File {
    model: Vocabulary,
}

#[derive(Debug, Deserialize)]
struct Vocabulary {
    vocab: Vec<(String, f64)>,
}

#[derive(Debug)]
pub struct Pieces {
    known: HashMap<String, (i64, f64)>,
    longest: usize,
}

impl Pieces {
    pub fn parse(json: &str) -> serde_json::Result<Self> {
        let file: File = serde_json::from_str(json)?;
        let known: HashMap<_, _> = (0..)
            .zip(file.model.vocab)
            .map(|(id, (piece, score))| (piece, (id, score)))
            .collect();
        let longest = known.keys().map(|piece| piece.chars().count()).max();
        Ok(Self {
            longest: longest.unwrap_or(0),
            known,
        })
    }

    pub fn encode(&self, text: &str) -> Vec<i64> {
        text.split_whitespace()
            .flat_map(|word| self.split(&format!("{SPACE}{word}")))
            .collect()
    }

    fn split(&self, word: &str) -> Vec<i64> {
        let mut edges: Vec<usize> = word.char_indices().map(|(at, _)| at).collect();
        edges.push(word.len());
        let mut best: Vec<(f64, usize, Vec<i64>)> = vec![(0.0, 0, Vec::new())];
        for end in 1..edges.len() {
            let reached = (end.saturating_sub(self.longest.max(1))..end)
                .filter_map(|start| {
                    let piece = &word[edges[start]..edges[end]];
                    let (ids, score) = match self.known.get(piece) {
                        Some((id, score)) => (vec![*id], *score),
                        None if start + 1 == end => (self.bytes(piece), BYTE_COST * 2.0),
                        None => return None,
                    };
                    Some((best[start].0 + score, start, ids))
                })
                .max_by(|one, other| one.0.total_cmp(&other.0));
            best.push(reached.unwrap_or((f64::NEG_INFINITY, end - 1, Vec::new())));
        }
        let mut path = Vec::new();
        let mut at = edges.len() - 1;
        while at > 0 {
            let (_, start, ids) = &best[at];
            path.push(ids.as_slice());
            at = *start;
        }
        path.into_iter().rev().flatten().copied().collect()
    }

    fn bytes(&self, piece: &str) -> Vec<i64> {
        piece
            .bytes()
            .filter_map(|byte| self.known.get(&format!("<0x{byte:02X}>")))
            .map(|(id, _)| *id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces() -> Pieces {
        Pieces::parse(
            r#"{"model": {"vocab": [
                ["<0xC3>", 0.0], ["<0xBC>", 0.0], ["▁", -3.0], ["▁o", -2.0], ["▁ol", -6.0],
                ["l", -3.0], ["á", -3.0], ["lá", -3.5], ["n", -4.0]
            ]}}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_likeliest_pieces_are_chosen() {
        assert_eq!(pieces().encode("olá  olá"), [3, 7, 3, 7]);
    }

    #[test]
    fn unknown_letters_become_bytes() {
        assert_eq!(pieces().encode("nü"), [2, 8, 0, 1]);
    }
}
