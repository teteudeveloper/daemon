use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use daemon_domain::{
    audio::AudioClip,
    listening::{SpeechEvent, UtteranceId},
};

pub(crate) const SAMPLE_RATE: u32 = 16_000;
pub(crate) const FRAME: usize = 512;

const START_PROBABILITY: f32 = 0.5;
const END_PROBABILITY: f32 = 0.35;
const PRE_ROLL: usize = frames(300);
const MIN_SPEECH: usize = frames(200);
const PAUSE: usize = frames(200);
const REST: usize = frames(700);
const TAIL: usize = frames(600);
const GLIMPSES: [usize; 2] = [frames(700), frames(1_200)];
const OPENING: usize = frames(2_500);
const MAX_SPEECH: usize = frames(120_000);

const fn frames(millis: usize) -> usize {
    millis * SAMPLE_RATE as usize / 1000 / FRAME
}

#[derive(Debug)]
pub(crate) struct Segmenter {
    patience: usize,
    pre_roll: VecDeque<f32>,
    current: Option<Utterance>,
    ignoring: bool,
    silent_frames: usize,
    last_id: u64,
}

#[derive(Debug)]
struct Utterance {
    id: UtteranceId,
    samples: Vec<f32>,
    frames: usize,
    voiced_frames: usize,
    opened: bool,
    paused: bool,
    enough: Option<usize>,
}

impl Segmenter {
    pub fn new(patience: Duration) -> Self {
        let mut segmenter = Self {
            patience: 0,
            pre_roll: VecDeque::new(),
            current: None,
            ignoring: false,
            silent_frames: 0,
            last_id: 0,
        };
        segmenter.set_patience(patience);
        segmenter
    }

    pub fn set_patience(&mut self, patience: Duration) {
        self.patience = silence(patience);
    }

    pub fn conclude(&mut self, id: UtteranceId, after: Duration) {
        if let Some(utterance) = &mut self.current
            && utterance.id == id
            && utterance.paused
        {
            utterance.enough = Some(silence(after));
        }
    }

    pub fn push(&mut self, frame: &[f32], probability: f32, now: Instant) -> Vec<SpeechEvent> {
        let threshold = if self.current.is_some() || self.ignoring {
            END_PROBABILITY
        } else {
            START_PROBABILITY
        };
        let voiced = probability >= threshold;
        self.silent_frames = if voiced { 0 } else { self.silent_frames + 1 };

        if self.ignoring {
            self.ignoring = self.silent_frames < REST;
            return Vec::new();
        }
        let mut events = Vec::new();
        if self.current.is_none() {
            if !voiced {
                self.remember(frame);
                return events;
            }
            events.push(self.start(now));
        }
        if let Some(utterance) = &mut self.current {
            utterance.samples.extend_from_slice(frame);
            utterance.frames += 1;
            utterance.voiced_frames += usize::from(voiced);
            utterance.paused &= !voiced;
            if voiced {
                utterance.enough = None;
            }
        }
        self.advance(&mut events);
        events
    }

    pub fn reset(&mut self) -> Option<SpeechEvent> {
        self.pre_roll.clear();
        self.ignoring = false;
        self.silent_frames = 0;
        self.current
            .take()
            .map(|utterance| SpeechEvent::Dropped { id: utterance.id })
    }

    pub fn finish(&mut self) -> Vec<SpeechEvent> {
        let mut events = Vec::new();
        self.close(&mut events);
        self.reset();
        events
    }

    pub fn is_idle(&self) -> bool {
        self.current.is_none()
    }

    pub fn discard(&mut self, id: UtteranceId) {
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.id == id)
        {
            self.current = None;
            self.ignoring = true;
        }
    }

    fn remember(&mut self, frame: &[f32]) {
        self.pre_roll.extend(frame);
        let excess = self.pre_roll.len().saturating_sub(PRE_ROLL * FRAME);
        self.pre_roll.drain(..excess);
    }

    fn start(&mut self, now: Instant) -> SpeechEvent {
        self.last_id += 1;
        let id = UtteranceId(self.last_id);
        self.current = Some(Utterance {
            id,
            samples: self.pre_roll.drain(..).collect(),
            frames: 0,
            voiced_frames: 0,
            opened: false,
            paused: false,
            enough: None,
        });
        SpeechEvent::Started { id, at: now }
    }

    fn advance(&mut self, events: &mut Vec<SpeechEvent>) {
        let Some(utterance) = &mut self.current else {
            return;
        };
        let id = utterance.id;
        let is_noise = utterance.voiced_frames < MIN_SPEECH;
        let patience = if is_noise {
            REST
        } else {
            utterance.enough.unwrap_or(self.patience)
        };
        if self.silent_frames >= patience.min(self.patience) || utterance.frames >= MAX_SPEECH {
            self.close(events);
            return;
        }
        if self.silent_frames == PAUSE && utterance.voiced_frames >= MIN_SPEECH {
            utterance.paused = true;
            events.extend(clip(&utterance.samples).map(|clip| SpeechEvent::Paused { id, clip }));
        }
        if GLIMPSES.contains(&utterance.frames)
            && !utterance.paused
            && utterance.voiced_frames >= MIN_SPEECH
        {
            events.extend(clip(&utterance.samples).map(|clip| SpeechEvent::Glimpse { id, clip }));
        }
        if !utterance.opened && utterance.frames >= OPENING {
            utterance.opened = true;
            let settled = utterance.paused;
            events.extend(clip(&utterance.samples).map(|clip| SpeechEvent::Opening {
                id,
                clip,
                settled,
            }));
        }
    }

    fn close(&mut self, events: &mut Vec<SpeechEvent>) {
        let Some(utterance) = self.current.take() else {
            return;
        };
        let id = utterance.id;
        if utterance.voiced_frames < MIN_SPEECH {
            events.push(SpeechEvent::Dropped { id });
            return;
        }
        let excess = self.silent_frames.saturating_sub(TAIL) * FRAME;
        let end = utterance.samples.len().saturating_sub(excess);
        let Some(clip) = clip(&utterance.samples[..end]) else {
            return;
        };
        let settled = utterance.paused;
        if !utterance.opened {
            events.push(SpeechEvent::Opening {
                id,
                clip: clip.clone(),
                settled,
            });
        }
        events.push(SpeechEvent::Finished { id, clip, settled });
    }
}

fn silence(duration: Duration) -> usize {
    let millis = usize::try_from(duration.as_millis()).unwrap_or(usize::MAX);
    let millis = millis.min(usize::MAX / SAMPLE_RATE as usize);
    frames(millis).max(PAUSE + 1)
}

fn clip(samples: &[f32]) -> Option<AudioClip> {
    AudioClip::new(samples, SAMPLE_RATE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick() -> Segmenter {
        Segmenter::new(Duration::from_millis(700))
    }

    fn feed(segmenter: &mut Segmenter, stretches: &[(usize, bool)]) -> Vec<SpeechEvent> {
        let now = Instant::now();
        stretches
            .iter()
            .flat_map(|(millis, speech)| std::iter::repeat_n(*speech, frames(*millis)))
            .flat_map(|speech| {
                let probability = if speech { 0.9 } else { 0.0 };
                segmenter.push(&[probability; FRAME], probability, now)
            })
            .collect()
    }

    fn kinds(events: &[SpeechEvent]) -> Vec<&'static str> {
        events
            .iter()
            .map(|event| match event {
                SpeechEvent::Started { .. } => "started",
                SpeechEvent::Glimpse { .. } => "glimpse",
                SpeechEvent::Paused { .. } => "paused",
                SpeechEvent::Opening { .. } => "opening",
                SpeechEvent::Finished { .. } => "finished",
                SpeechEvent::Dropped { .. } => "dropped",
            })
            .collect()
    }

    #[test]
    fn short_phrases_open_when_they_finish() {
        let events = feed(&mut quick(), &[(1000, false), (800, true), (900, false)]);
        assert_eq!(
            kinds(&events),
            ["started", "glimpse", "paused", "opening", "finished"]
        );
        let SpeechEvent::Finished { clip, settled, .. } = &events[4] else {
            unreachable!()
        };
        assert!(settled);
        let millis = clip.duration().as_millis();
        assert!((1650..1850).contains(&millis), "{millis}");
        assert_eq!(clip.samples()[0], 0.0);
    }

    #[test]
    fn long_phrases_open_before_they_finish() {
        let mut segmenter = quick();
        let events = feed(&mut segmenter, &[(3000, true)]);
        assert_eq!(kinds(&events), ["started", "glimpse", "glimpse", "opening"]);
        let events = feed(&mut segmenter, &[(400, false), (500, true), (800, false)]);
        assert_eq!(kinds(&events), ["paused", "paused", "finished"]);
    }

    #[test]
    fn noises_are_dropped() {
        let events = feed(&mut quick(), &[(100, true), (900, false)]);
        assert_eq!(kinds(&events), ["started", "dropped"]);
    }

    #[test]
    fn rejected_speech_is_erased_until_the_next_pause() {
        let mut segmenter = quick();
        feed(&mut segmenter, &[(3000, true)]);
        segmenter.discard(UtteranceId(1));
        assert!(segmenter.current.is_none());
        assert!(feed(&mut segmenter, &[(60_000, true)]).is_empty());
        let events = feed(&mut segmenter, &[(800, false), (500, true), (800, false)]);
        assert_eq!(kinds(&events), ["started", "paused", "opening", "finished"]);
    }

    #[test]
    fn endless_speech_is_cut() {
        let events = feed(&mut quick(), &[(121_000, true)]);
        assert_eq!(
            kinds(&events)[..5],
            ["started", "glimpse", "glimpse", "opening", "finished"]
        );
    }

    #[test]
    fn a_pause_followed_by_speech_is_not_the_end() {
        let mut segmenter = quick();
        feed(&mut segmenter, &[(3000, true), (400, false)]);
        let events = feed(&mut segmenter, &[(118_000, true)]);
        assert!(matches!(
            events[0],
            SpeechEvent::Finished { settled: false, .. }
        ));
    }

    #[test]
    fn a_reset_reports_the_interrupted_utterance() {
        let mut segmenter = quick();
        feed(&mut segmenter, &[(500, true)]);
        assert!(matches!(
            segmenter.reset(),
            Some(SpeechEvent::Dropped { .. })
        ));
        assert_eq!(segmenter.reset(), None);
    }

    #[test]
    fn a_patient_listener_waits_for_the_rest() {
        let mut segmenter = Segmenter::new(Duration::from_secs(3));
        let events = feed(
            &mut segmenter,
            &[(3000, true), (2500, false), (2000, true), (2900, false)],
        );
        assert_eq!(
            kinds(&events),
            [
                "started", "glimpse", "glimpse", "opening", "paused", "paused"
            ]
        );
        let events = feed(&mut segmenter, &[(200, false)]);
        let [SpeechEvent::Finished { clip, settled, .. }] = events.as_slice() else {
            panic!("{:?}", kinds(&events));
        };
        assert!(settled);
        let millis = clip.duration().as_millis();
        assert!((7900..8300).contains(&millis), "{millis}");

        let events = feed(&mut segmenter, &[(100, true), (800, false)]);
        assert_eq!(kinds(&events), ["started", "dropped"]);
    }

    #[test]
    fn a_complete_sentence_ends_sooner() {
        let id = UtteranceId(1);
        let mut segmenter = Segmenter::new(Duration::from_secs(3));
        feed(&mut segmenter, &[(1000, true), (300, false)]);
        segmenter.conclude(id, Duration::from_millis(450));
        assert_eq!(
            kinds(&feed(&mut segmenter, &[(200, false)])),
            ["opening", "finished"]
        );

        let id = UtteranceId(2);
        feed(&mut segmenter, &[(1000, true), (300, false)]);
        segmenter.conclude(id, Duration::from_millis(450));
        feed(&mut segmenter, &[(1000, true)]);
        segmenter.conclude(id, Duration::from_millis(450));
        let events = feed(&mut segmenter, &[(1000, false)]);
        assert!(!kinds(&events).contains(&"finished"));
    }

    #[test]
    fn what_was_being_said_can_be_completed() {
        let mut segmenter = quick();
        feed(&mut segmenter, &[(1000, true)]);
        assert_eq!(kinds(&segmenter.finish()), ["opening", "finished"]);
        feed(&mut segmenter, &[(100, true)]);
        assert_eq!(kinds(&segmenter.finish()), ["dropped"]);
        assert!(segmenter.finish().is_empty());
    }
}
