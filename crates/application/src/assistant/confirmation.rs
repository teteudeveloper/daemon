use std::time::{Duration, Instant};

use daemon_domain::{
    approval::{AwaitingAction, PendingAction, Reply, Resolution},
    audit::{AuditEntry, Stage},
    language::Language,
    state::AssistantState,
    text::fold,
};

use crate::translation::{Phrase, is_confirmed_in, translate};
use crate::understanding::noise::is_noise;

use super::{Assistant, Request, Said, note, now};

const ENDING: Duration = Duration::from_secs(2);
const MAX_QUESTIONS: u32 = 4;
const REMOTE_DELAY: Duration = Duration::from_secs(7);

impl Assistant {
    pub(super) async fn ask(&mut self, pending: PendingAction, request: Request) {
        let question = format!("{} Confirma?", pending.description());
        self.asking = true;
        let said = match self.question_abroad(pending.description()).await {
            Some(question) => self.say_in(&question, &self.language.clone()).await,
            None => self.say_in(&question, &Language::Portuguese).await,
        };
        self.asking = false;
        match said {
            Said::Heard => {}
            Said::Failed => {
                self.enter(AssistantState::Idle);
                return;
            }
            Said::Interrupted => {
                let (Request::Model(mut turn) | Request::Direct(mut turn)) = request;
                if self.agent.offers(pending.tool()) {
                    turn.failed(pending.tool(), "the user interrupted the question");
                    self.history.add(turn.close("Cancelado."), now());
                }
                return;
            }
        }
        self.questions = 1;
        self.turn = Some(request);
        self.await_reply(pending.question_finished(now(), self.window()));
    }

    async fn question_abroad(&self, description: &str) -> Option<String> {
        if !self.is_foreign() {
            return None;
        }
        let ending = Phrase::Confirm.in_language(&self.language)?;
        let description = translate(&self.agent, description, &self.language).await?;
        Some(format!("{description} {ending}"))
    }

    pub(super) async fn ask_again(&mut self, awaiting: AwaitingAction) {
        self.questions += 1;
        let called = self.config.assistant.vocative();
        let word = &self.config.security.confirmation_words[0];
        let text = format!("Não entendi{called}. Diga {word} ou cancela.");
        self.asking = true;
        let said = self.say_phrase(Phrase::AskAgain, &text).await;
        self.asking = false;
        match said {
            Said::Heard => self.await_reply(awaiting.question_repeated(now(), self.window())),
            Said::Failed => {
                self.turn = None;
                self.enter(AssistantState::Idle);
            }
            Said::Interrupted => {
                self.record_answer(&awaiting, Stage::Cancelled);
                self.forsake(&awaiting, "the user interrupted the question");
            }
        }
    }

    pub(super) fn window(&self) -> Duration {
        let window = Duration::from_secs(self.config.security.confirmation_seconds);
        if self.is_remote {
            window + REMOTE_DELAY
        } else {
            window
        }
    }

    pub(super) fn await_reply(&mut self, awaiting: AwaitingAction) {
        self.enter(AssistantState::AwaitingConfirmation {
            action_id: awaiting.id(),
            expires_at: awaiting.expires_at(),
        });
        self.pending = Some(awaiting);
        let question = self.voice.saying();
        self.heard.take_if(|heard| {
            !heard.overlaps
                || now().duration_since(heard.at) > ENDING
                || self.rules.is_mentioned_in(&question)
        });
        if self.heard.is_none() {
            self.listening_since = now();
        }
    }

    pub(super) fn forsake(&mut self, awaiting: &AwaitingAction, reason: &str) {
        let (tool, _) = awaiting.proposal();
        if let Some(Request::Model(mut turn) | Request::Direct(mut turn)) = self.turn.take()
            && self.agent.offers(tool)
        {
            turn.failed(tool, reason);
            self.history.add(turn.close("Cancelado."), now());
        }
    }

    pub(super) async fn on_reply(&mut self, spoken: &str, heard_at: Instant, overlaps: bool) {
        let Some(awaiting) = self.pending.take() else {
            self.enter(AssistantState::Idle);
            return;
        };
        let called = self.config.assistant.vocative();
        let reply = match if overlaps {
            self.rules.read_exactly(spoken)
        } else {
            self.rules.read(spoken)
        } {
            Reply::Unrecognized if self.is_foreign() && is_confirmed_in(spoken, &self.language) => {
                Reply::Confirm
            }
            reply => reply,
        };
        if heard_at >= awaiting.expires_at() {
            self.record_answer(&awaiting, Stage::Expired);
            self.forsake(&awaiting, "the user did not confirm it in time");
        } else if reply == Reply::Cancel {
            self.record_answer(&awaiting, Stage::Cancelled);
            self.forsake(&awaiting, "the user cancelled it");
        }
        match awaiting.resolve(reply, heard_at) {
            Resolution::Approved(action) => {
                let tool = action.tool().to_owned();
                let report = self.execute(action, Stage::Confirmed).await;
                match self.turn.take() {
                    Some(Request::Model(mut turn))
                        if !report.said.is_empty() && !self.is_interrupted() =>
                    {
                        note(&mut turn, &tool, report.result);
                        self.converse(turn).await;
                    }
                    Some(Request::Model(turn) | Request::Direct(turn)) => {
                        self.answer(turn, &tool, report).await;
                    }
                    None => self.respond(&report.said).await,
                }
            }
            Resolution::Cancelled => {
                self.respond_phrase(Phrase::Cancelled, &format!("Cancelado{called}."))
                    .await;
            }
            Resolution::Expired => {
                self.respond_phrase(
                    Phrase::Expired,
                    &format!("O prazo acabou{called}. Cancelei."),
                )
                .await;
            }
            Resolution::StillWaiting(awaiting) if overlaps || self.is_enough(spoken) => {
                self.pending = Some(awaiting);
            }
            Resolution::StillWaiting(awaiting) => self.ask_again(awaiting).await,
        }
    }

    fn is_enough(&self, spoken: &str) -> bool {
        spoken.is_empty()
            || self.questions >= MAX_QUESTIONS
            || (self.questions > 1 && is_noise(spoken, false) && fold(spoken) != "sim")
    }

    pub(super) fn record_answer(&self, awaiting: &AwaitingAction, stage: Stage) {
        let (tool, args) = awaiting.proposal();
        self.record(&AuditEntry {
            action: Some(awaiting.id().get()),
            tool,
            args,
            stage,
            detail: None,
        });
    }
}
