use daemon_domain::text::fold;

use crate::{
    agent::Turn,
    tools,
    understanding::commands::{self, Command},
};

use super::{Assistant, Attempt, now};

const STARTERS: &[&str] = &[
    "ativa o ",
    "ativa ",
    "ativar ",
    "comeca o ",
    "comeca ",
    "inicia o ",
    "inicia ",
    "liga o ",
    "liga ",
    "entra no ",
];

impl Assistant {
    pub(super) fn routine(&self, request: &str) -> Option<(String, Vec<String>)> {
        let folded = fold(request);
        let asked = commands::without_courtesy(&folded);
        let bare = STARTERS
            .iter()
            .find_map(|starter| asked.strip_prefix(starter))
            .unwrap_or(asked);
        self.config
            .routines
            .iter()
            .find(|(name, _)| [asked, bare].contains(&fold(name).as_str()))
            .map(|(name, steps)| (name.clone(), steps.clone()))
    }

    pub(super) async fn run_routine(&mut self, request: &str, name: &str, steps: &[String]) {
        let mut said = Vec::new();
        for step in steps {
            let Some(command) = commands::recognize(step) else {
                said.push(format!("Não entendi o passo \"{step}\"."));
                continue;
            };
            let answers = matches!(command, Command::Tell(_));
            let (tool, args) = tools::request(command);
            match self.attempt(tool, args).await {
                Attempt::Done(report) => {
                    if answers || report.result.is_err() {
                        said.push(report.said);
                    }
                }
                Attempt::NeedsConfirmation(_) => said.push(format!(
                    "Pulei \"{step}\", porque isso precisa da sua confirmação."
                )),
            }
            if self.is_interrupted() {
                return;
            }
        }
        if said.is_empty() {
            said.push(format!("Pronto, {name}."));
        }
        let text = said.join(" ");
        self.history.add(Turn::new(request).close(&text), now());
        self.respond(&text).await;
    }
}
