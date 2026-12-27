use std::{sync::Arc, time::Duration};

use anyhow::Result;
use daemon_domain::{
    language::Language,
    listening::InputMode,
    model::{ChatMessage, ModelError, ToolCall},
    state::AssistantState,
    text::fold,
    tool_names,
};
use daemon_ipc::Face;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::agent::{
    Progress, Step, Turn,
    prompt::{self},
};

use super::{Assistant, Attempt, Request, interruption::Ears, note, now};

/// Sentences written ahead of the one being synthesized.
const SENTENCES: usize = 16;
/// For each time the model is consulted, including loading it.
const MODEL_TIMEOUT: Duration = Duration::from_secs(60);
/// How the model offers more help at the end of an answer.
const OFFERS: &[&str] = &["se quiser", "se precisar", "posso ajudar"];

impl Assistant {
    /// Alternates between the model and the tools until there is an answer.
    pub(super) async fn converse(&mut self, mut turn: Turn) {
        self.capture.set_mode(InputMode::Overhearing);
        // Said if the model fails after something was already done.
        let mut done = String::new();
        let trouble = loop {
            self.enter(AssistantState::Thinking);
            match self.agent.next(&mut turn) {
                Step::Call(ToolCall { tool, args }) => match self.attempt(&tool, args).await {
                    Attempt::Done(report) => {
                        if report.result.is_ok() {
                            done = report.said;
                        }
                        note(&mut turn, &tool, report.result);
                        if self.is_interrupted() {
                            self.history.add(turn.close("Interrompido."), now());
                            return;
                        }
                    }
                    Attempt::NeedsConfirmation(pending) => {
                        self.ask(pending, Request::Model(turn)).await;
                        return;
                    }
                },
                Step::Think => match self.think(&mut turn).await {
                    // Nobody heard an answer, so what comes next completes it.
                    Ok(None) if turn.is_untouched() && self.voice.saying().is_empty() => {
                        self.unanswered = Some(turn.request().to_owned());
                        return;
                    }
                    Ok(None) => {
                        let said = self.voice.saying();
                        let said = match said.trim() {
                            "" => "Interrompido.",
                            said => said,
                        };
                        self.history.add(turn.close(said), now());
                        return;
                    }
                    Ok(Some(Progress::Answered)) => {
                        self.history.add(turn.into_messages(), now());
                        self.listen_again().await;
                        self.follow_up();
                        return;
                    }
                    Ok(Some(Progress::Continue)) => {}
                    Ok(Some(Progress::Unfounded)) => break "Não consegui fazer isso",
                    Err(error) => {
                        error!(%error, "the model failed");
                        self.show_failure();
                        break match error {
                            ModelError::Unavailable(_) => {
                                "A inteligência local não está respondendo, \
                                 mas os comandos diretos continuam funcionando"
                            }
                            ModelError::ModelNotFound(_) => {
                                "O modelo de linguagem não está instalado, \
                                 mas os comandos diretos continuam funcionando"
                            }
                            ModelError::Remote(_) => {
                                "O modelo configurado roda fora deste computador, \
                                 então não vou usá-lo"
                            }
                            ModelError::InvalidResponse(_) => {
                                "A inteligência local falhou no meio da resposta"
                            }
                        };
                    }
                },
                Step::Confused => break "Não entendi bem o pedido. Pode dizer de outro jeito",
                Step::TooManyCalls => break "Parei no meio, porque o pedido tem passos demais",
            }
        };
        let text = if done.is_empty() {
            self.address(&format!("{trouble}."))
        } else {
            format!("{done} {}", self.address(&format!("{trouble}.")))
        };
        self.history.add(turn.close(&text), now());
        self.respond(&text).await;
    }

    /// Consults the model, speaking its answer while it is still being written.
    /// Returns nothing if it was interrupted.
    pub(super) async fn think(&mut self, turn: &mut Turn) -> Result<Option<Progress>, ModelError> {
        let started = now();
        let system = self.instructions();
        let mut history = self.history.messages();
        history.extend(self.context(turn.request()).await.map(ChatMessage::System));
        let (speak, mut sentences) = mpsc::channel::<String>(SENTENCES);
        let (relay, texts) = mpsc::channel(1);
        let looks = self.looks();
        let (agent, voice, language) = (&self.agent, &self.voice, &self.language);
        let ears = Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice,
            looks,
        };
        let (state, status) = (&mut self.state, &self.status);
        let title = fold(&self.config.assistant.address_user_as);
        let relay = async move {
            let mut answered = false;
            while let Some(sentence) = sentences.recv().await {
                // The model sometimes leaves the title alone, after the answer,
                // or offers more help, which only makes it longer.
                let folded = fold(&sentence);
                let offers = answered && OFFERS.iter().any(|offer| folded.starts_with(offer));
                if folded == title || offers {
                    continue;
                }
                answered = true;
                if *state != AssistantState::Speaking {
                    info!(waited = ?(now() - started), "answer started");
                    *state = AssistantState::Speaking;
                    status.send_modify(|status| status.face = Face::Speaking);
                }
                if relay.send(sentence).await.is_err() {
                    break;
                }
            }
        };
        let think = tokio::time::timeout(MODEL_TIMEOUT, agent.think(system, history, turn, speak));
        let work = async { tokio::join!(think, relay, voice.say_all(texts, language)) };
        let outcome = tokio::select! {
            outcome = work => Ok(outcome),
            interruption = ears.interruption() => Err(interruption),
        };
        let (progress, (), spoken) = match outcome {
            Ok(outcome) => outcome,
            Err(interruption) => {
                self.interrupt(interruption);
                return Ok(None);
            }
        };
        if let Err(error) = spoken {
            error!(error = format!("{error:#}"), "could not speak");
        }
        let progress = progress
            .unwrap_or_else(|_| Err(ModelError::Unavailable("tempo esgotado".to_owned())))?;
        self.model_used = Some(now());
        Ok(Some(progress))
    }

    pub(super) fn instructions(&self) -> String {
        let date = (self.today)().unwrap_or_else(|error| {
            warn!(%error, "could not tell the date");
            String::new()
        });
        prompt::system(&prompt::Context {
            name: &self.config.assistant.name,
            user: &self.config.assistant.address_user_as,
            is_feminine: self.config.tts.is_feminine(),
            language: match self.language {
                Language::English => "inglês",
                Language::Spanish => "espanhol",
                Language::Italian => "italiano",
                _ => "português do Brasil",
            },
            date: &date,
            online: self.agent.offers(tool_names::WEB_SEARCH),
            background: &self.background,
        })
    }

    /// Loads the model in the background. Failing is not a problem yet: whoever
    /// needs it will find out.
    pub(super) fn prepare_model(&mut self) {
        self.model_used = Some(now());
        let (agent, system) = (Arc::clone(&self.agent), self.instructions());
        tokio::spawn(async move {
            match agent.prepare(system).await {
                Ok(()) => info!("language model ready"),
                Err(error) => warn!(%error, "language model not ready"),
            }
        });
    }
}
