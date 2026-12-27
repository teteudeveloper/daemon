use anyhow::Result;
use daemon_domain::{model::ToolCall, state::AssistantState, text::fold, tool_names};
use serde_json::{Value, json};

use crate::{
    agent::Turn,
    tools::{self, ForgetEverythingTool, PronounceTool, RenameTool},
    understanding::{
        commands,
        controls::{self, Control},
        research,
    },
};

use super::{Assistant, Attempt, Report, Request, now};

impl Assistant {
    pub(super) async fn on_request(&mut self, request: &str) {
        self.enter(AssistantState::Thinking);
        let user = self.config.assistant.address_user_as.clone();
        if request.is_empty() {
            self.respond("Oi, pode falar.").await;
            return;
        }
        // The conversation may have ended while the microphone was in use.
        if self.history.ends_at().is_some_and(|end| now() >= end) {
            self.end_conversation();
        }
        match controls::recognize(request) {
            Some(Control::Rename { name }) => {
                self.direct(request, RenameTool::NAME, RenameTool::arguments(&name))
                    .await;
            }
            Some(Control::StopListening) => {
                self.say("Certo, microfone desligado.").await;
                self.capture.mute();
            }
            Some(Control::Quit) => {
                self.say("Até logo.").await;
                self.quitting = true;
            }
            Some(Control::Introduce) => {
                let is_feminine = self.config.tts.is_feminine();
                self.respond(&introduction(&user, is_feminine)).await;
            }
            Some(Control::Stop) => self.follow_up(),
            Some(Control::Remember { what }) => self.remember(what).await,
            Some(Control::ForgetLast) => self.forget_last().await,
            Some(Control::ForgetAbout { what }) => self.forget_about(&what).await,
            Some(Control::ForgetEverything) => {
                self.direct(request, ForgetEverythingTool::NAME, json!({}))
                    .await;
            }
            Some(Control::TellMemories) => self.tell_memories().await,
            Some(Control::NewConversation) => self.new_conversation().await,
            Some(Control::ResumeConversation { about }) => {
                self.resume_conversation(&about).await;
            }
            Some(Control::Pronounce { term, spoken }) => {
                let args = PronounceTool::arguments(&term, &spoken);
                self.direct(request, PronounceTool::NAME, args).await;
            }
            None => match commands::recognize(request) {
                Some(command) => {
                    let (tool, args) = tools::request(command);
                    self.direct(request, tool, args).await;
                }
                None => match research::query(request) {
                    Some(query) if self.agent.offers(tool_names::WEB_SEARCH) => {
                        self.look_up(request, &query).await;
                    }
                    _ => self.converse(Turn::new(request)).await,
                },
            },
        }
    }

    /// Runs what fixed rules understood, without the model.
    pub(super) async fn direct(&mut self, request: &str, name: &str, args: Value) {
        let call = ToolCall {
            tool: name.to_owned(),
            args: args.clone(),
        };
        let turn = Turn::with_call(request, call);
        match self.attempt(name, args).await {
            // Badly transcribed names are easier for the model, which knows what
            // is installed. Nothing was done yet.
            Attempt::Done(Report { result: Err(_), .. })
                if is_about_application(name) && !self.is_interrupted() =>
            {
                self.converse(Turn::new(request)).await;
            }
            Attempt::Done(report) => self.answer(turn, name, report).await,
            Attempt::NeedsConfirmation(pending) => {
                self.ask(pending, Request::Direct(turn)).await;
            }
        }
    }

    /// Searches before the model is consulted, which would only ask for it.
    pub(super) async fn look_up(&mut self, request: &str, query: &str) {
        let args = json!({ "query": query });
        let call = ToolCall {
            tool: tool_names::WEB_SEARCH.to_owned(),
            args: args.clone(),
        };
        let mut turn = Turn::with_call(request, call);
        if let Attempt::Done(report) = self.attempt(tool_names::WEB_SEARCH, args).await {
            note(&mut turn, tool_names::WEB_SEARCH, report.result);
        }
        if self.is_interrupted() {
            self.history.add(turn.close("Interrompido."), now());
        } else {
            self.converse(turn).await;
        }
    }

    /// Says the result of a direct request, which the model may need later.
    pub(super) async fn answer(&mut self, mut turn: Turn, tool: &str, report: Report) {
        if self.agent.offers(tool) {
            note(&mut turn, tool, report.result);
            self.history.add(turn.close(&report.said), now());
        }
        if !self.is_interrupted() {
            self.respond(&report.said).await;
        }
    }
}

fn is_about_application(tool: &str) -> bool {
    [tool_names::OPEN_APPLICATION, tool_names::CLOSE_APPLICATION].contains(&tool)
}

/// "Sou a assistente pessoal do senhor Carlos."
fn introduction(user: &str, is_feminine: bool) -> String {
    let titles = ["senhora", "dona", "doutora"];
    let first = fold(user);
    let first = first.split(' ').next().unwrap_or_default();
    let of = if titles.contains(&first) { "da" } else { "do" };
    let the = if is_feminine { "a" } else { "o" };
    format!("Sou {the} assistente pessoal {of} {user}.")
}

/// Leaves the result of a tool where the model will see it.
pub(super) fn note(turn: &mut Turn, tool: &str, result: Result<Value, String>) {
    match result {
        Ok(data) => turn.succeeded(tool, data),
        Err(reason) => turn.failed(tool, &reason),
    }
}
