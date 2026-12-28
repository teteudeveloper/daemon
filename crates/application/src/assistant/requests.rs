use anyhow::Result;
use daemon_domain::{
    approval::Reply, language::Language, model::ToolCall, state::AssistantState, tool_names,
};
use serde_json::{Value, json};

use crate::{
    agent::Turn,
    agent::prompt,
    tools::{self, ForgetEverythingTool, PronounceTool, RenameTool},
    translation::{Phrase, known, translate},
    understanding::{
        commands,
        controls::{self, Control},
        limits, reminders, research,
    },
};

use super::{Assistant, Attempt, Report, Request, now};

impl Assistant {
    pub(super) async fn on_request(&mut self, request: &str) {
        self.enter(AssistantState::Thinking);
        if request.is_empty() {
            self.respond_phrase(Phrase::Greeting, "Oi, pode falar.")
                .await;
            return;
        }
        if self.history.ends_at().is_some_and(|end| now() >= end) {
            self.end_conversation();
        }
        if self.rules.read(request) == Reply::Confirm {
            let called = self.config.assistant.vocative();
            self.respond(&format!("Não tem nada esperando confirmação{called}."))
                .await;
            return;
        }
        let foreign = self.is_foreign();
        let understood = if let Some(known) = known(request).filter(|_| foreign) {
            Some(known.into())
        } else if foreign && controls::recognize(request) != Some(Control::Stop) {
            translate(&self.agent, request, &Language::Portuguese).await
        } else {
            None
        };
        let understood = understood.as_deref().unwrap_or(request);
        if let Some(asked) = reminders::recognize(understood) {
            self.on_reminder_request(asked).await;
            return;
        }
        if let Some((name, steps)) = self.routine(understood) {
            self.run_routine(request, &name, &steps).await;
            return;
        }
        if let Some(limit) = limits::recognize(understood) {
            self.respond(limit).await;
            return;
        }
        match controls::recognize(understood) {
            Some(Control::Rename { name }) => {
                self.direct(request, RenameTool::NAME, RenameTool::arguments(&name))
                    .await;
            }
            Some(Control::StopListening) => {
                self.say_phrase(Phrase::MicrophoneOff, "Certo, microfone desligado.")
                    .await;
                self.capture.mute();
            }
            Some(Control::Quit) => {
                self.say_phrase(Phrase::Goodbye, "Até logo.").await;
                self.quitting = true;
            }
            Some(Control::Introduce) => {
                let is_feminine = self.config.tts.is_feminine();
                let user = &self.config.assistant.address_user_as;
                let text = prompt::introduction(user, is_feminine);
                self.respond(&text).await;
            }
            Some(Control::LearnVoice) => self.learn_voice().await,
            Some(Control::ForgetVoice) => self.forget_voice().await,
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
            None => match commands::recognize(understood) {
                Some(command) => {
                    let (tool, args) = tools::request(command);
                    self.direct(request, tool, args).await;
                }
                None if self.agent.offers(tool_names::WEATHER)
                    && let Some(city) = research::forecast_city(understood) =>
                {
                    self.look_up(request, tool_names::WEATHER, json!({ "city": city }))
                        .await;
                }
                None => match research::query(understood, &self.config.web.private_terms) {
                    Some(query) if self.agent.offers(tool_names::WEB_SEARCH) => {
                        self.look_up(request, tool_names::WEB_SEARCH, json!({ "query": query }))
                            .await;
                    }
                    _ => {
                        let turn = Turn::new(request).understood_as(understood, foreign);
                        self.converse(turn).await;
                    }
                },
            },
        }
    }

    pub(super) async fn direct(&mut self, request: &str, name: &str, args: Value) {
        let call = ToolCall {
            tool: name.to_owned(),
            args: args.clone(),
        };
        let turn = Turn::with_call(request, call);
        let mut attempt = self.attempt(name, args.clone()).await;
        let mut name = name;
        if name == tool_names::OPEN_APPLICATION
            && matches!(&attempt, Attempt::Done(Report { result: Err(_), .. }))
            && self.agent.offers(tool_names::OPEN_WEBSITE)
            && !self.is_interrupted()
        {
            let site = json!({ "site": args["application"] });
            if let Attempt::Done(report) = self.attempt(tool_names::OPEN_WEBSITE, site).await
                && report.result.is_ok()
            {
                name = tool_names::OPEN_WEBSITE;
                attempt = Attempt::Done(report);
            }
        }
        match attempt {
            Attempt::Done(Report { result: Err(_), .. })
                if is_worth_a_thought(name) && !self.is_interrupted() =>
            {
                self.converse(Turn::new(request)).await;
            }
            Attempt::Done(report) => self.answer(turn, name, report).await,
            Attempt::NeedsConfirmation(pending) => {
                self.ask(pending, Request::Direct(turn)).await;
            }
        }
    }

    pub(super) async fn look_up(&mut self, request: &str, tool: &str, args: Value) {
        let call = ToolCall {
            tool: tool.to_owned(),
            args: args.clone(),
        };
        let mut turn = Turn::with_call(request, call);
        if let Attempt::Done(report) = self.attempt(tool, args).await {
            note(&mut turn, tool, report.result);
        }
        if self.is_interrupted() {
            self.history.add(turn.close("Interrompido."), now());
        } else {
            self.converse(turn).await;
        }
    }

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

fn is_worth_a_thought(tool: &str) -> bool {
    [
        tool_names::OPEN_APPLICATION,
        tool_names::OPEN_WEBSITE,
        tool_names::CLOSE_APPLICATION,
    ]
    .contains(&tool)
}

pub(super) fn note(turn: &mut Turn, tool: &str, result: Result<Value, String>) {
    match result {
        Ok(data) => turn.succeeded(tool, data),
        Err(reason) => turn.failed(tool, &reason),
    }
}
