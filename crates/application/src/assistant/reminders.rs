use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use daemon_domain::{
    memory::MemoryError,
    reminder::{NewReminder, Notifier, Reminder, ReminderStore},
    state::AssistantState,
    text::relevance,
};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use tracing::{info, warn};

use super::{Assistant, now};
use crate::understanding::reminders::{Day, ReminderRequest, When, describe};

const CHECK: Duration = Duration::from_secs(20);
const LATE: Duration = Duration::from_secs(5 * 60);
const ENOUGH: f64 = 0.5;
const MAX_TOLD: usize = 6;

pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

pub(super) struct Reminders {
    pub store: Arc<dyn ReminderStore>,
    pub notifier: Arc<dyn Notifier>,
    pub clock: Clock,
    pending: Vec<Reminder>,
}

impl Reminders {
    pub fn new(store: Arc<dyn ReminderStore>, notifier: Arc<dyn Notifier>, clock: Clock) -> Self {
        Self {
            store,
            notifier,
            clock,
            pending: Vec::new(),
        }
    }

    pub async fn load(&mut self) {
        match self.store.scheduled().await {
            Ok(pending) => self.pending = pending,
            Err(error) => warn!(%error, "could not read the reminders"),
        }
    }

    pub fn next(&self) -> Option<Duration> {
        let due = self.pending.iter().map(|reminder| reminder.due).min()?;
        let left = due.duration_since((self.clock)()).unwrap_or_default();
        Some(left.min(CHECK))
    }

    fn take_due(&mut self) -> Vec<Reminder> {
        let time = (self.clock)();
        let (due, later) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|reminder| reminder.due <= time);
        self.pending = later;
        due
    }

    fn zoned(&self, time: SystemTime) -> Option<ZonedDateTime> {
        Some(
            Timestamp::try_from(time)
                .ok()?
                .to_zoned_datetime(TimeZone::system()),
        )
    }

    fn now(&self) -> ZonedDateTime {
        self.zoned((self.clock)())
            .unwrap_or_else(ZonedDateTime::now)
    }

    fn describe(&self, reminder: &Reminder) -> String {
        let when = self
            .zoned(reminder.due)
            .map_or_else(String::new, |due| describe(&due, &self.now()));
        if reminder.text.is_empty() {
            format!("um alarme {when}")
        } else {
            format!("{} {when}", reminder.text)
        }
    }
}

impl Assistant {
    pub(super) fn can_remind(&self) -> bool {
        self.heard.is_none()
            && self.pending.is_none()
            && matches!(
                self.state,
                AssistantState::Idle | AssistantState::FollowUp { .. } | AssistantState::Muted
            )
    }

    pub(super) async fn on_reminder(&mut self) {
        for reminder in self.reminders.take_due() {
            if let Err(error) = self.reminders.store.dismiss(reminder.id).await {
                warn!(%error, "could not dismiss a reminder");
            }
            let elapsed = (self.reminders.clock)()
                .duration_since(reminder.due)
                .unwrap_or_default();
            let called = self.config.assistant.vocative();
            let text = match (reminder.text.as_str(), elapsed > LATE) {
                ("", false) => format!("O tempo acabou{called}."),
                ("", true) => format!("Seu alarme já passou{called}."),
                (what, false) => format!("Lembrete{called}: {what}."),
                (what, true) => format!("Lembrete atrasado{called}: {what}."),
            };
            info!("reminder due");
            self.reminders.notifier.notify(&text);
            let resumed = self.state;
            self.say(&text).await;
            if !self.is_interrupted() && resumed != AssistantState::Muted {
                self.follow_up();
            }
        }
    }

    pub(super) async fn on_reminder_request(&mut self, request: ReminderRequest) {
        let called = self.config.assistant.vocative();
        let text = match request {
            ReminderRequest::Create { what, when } => self.schedule(what, when).await,
            ReminderRequest::WithoutTime => {
                format!("Quando{called}? Diga, por exemplo: me lembra disso às três da tarde.")
            }
            ReminderRequest::List => self.tell_reminders(None),
            ReminderRequest::Agenda { day } => self.tell_reminders(Some(day)),
            ReminderRequest::Cancel { about } => self.cancel_reminder(&about).await,
            ReminderRequest::CancelAll => {
                let all = std::mem::take(&mut self.reminders.pending);
                let count = all.len();
                match self.dismiss(all).await {
                    Ok(()) if count == 0 => format!("Você não tem lembretes{called}."),
                    Ok(()) => format!("Pronto{called}. Cancelei todos os lembretes."),
                    Err(error) => self.memory_failed(&error),
                }
            }
        };
        self.history.touch(now());
        self.respond(&text).await;
    }

    async fn schedule(&mut self, what: String, when: When) -> String {
        let called = self.config.assistant.vocative();
        let time = self.reminders.now();
        let Some(due) = when.resolve(&time) else {
            return format!("Esse horário já passou{called}.");
        };
        let reminder = NewReminder {
            text: what,
            due: SystemTime::UNIX_EPOCH
                + Duration::from_secs(due.timestamp().as_second().unsigned_abs()),
        };
        match self.reminders.store.schedule(reminder.clone()).await {
            Ok(id) => {
                self.reminders.pending.push(Reminder {
                    id,
                    text: reminder.text,
                    due: reminder.due,
                });
                format!("Certo{called}. Aviso {}.", describe(&due, &time))
            }
            Err(MemoryError::ContainsSecret) => {
                format!("Isso parece ter uma senha ou outro segredo{called}, então não guardei.")
            }
            Err(error) => self.memory_failed(&error),
        }
    }

    fn tell_reminders(&self, day: Option<Day>) -> String {
        let called = self.config.assistant.vocative();
        let now = self.reminders.now();
        let mut pending: Vec<&Reminder> = self.reminders.pending.iter().collect();
        pending.retain(|reminder| {
            day.is_none_or(|day| {
                let due = self.reminders.zoned(reminder.due);
                due.is_some_and(|due| day.is(&due, &now))
            })
        });
        pending.sort_by_key(|reminder| reminder.due);
        if let Some(day) = day.filter(|_| pending.is_empty()) {
            return format!("Você não tem nada marcado {}{called}.", day.name());
        }
        if pending.is_empty() {
            return format!("Você não tem lembretes{called}.");
        }
        let told: Vec<String> = pending
            .iter()
            .take(MAX_TOLD)
            .map(|reminder| self.reminders.describe(reminder))
            .collect();
        let rest = match pending.len().saturating_sub(MAX_TOLD) {
            0 => String::new(),
            1 => " E mais um.".to_owned(),
            more => format!(" E mais {more}."),
        };
        format!("Você tem{called}: {}.{rest}", told.join("; "))
    }

    async fn cancel_reminder(&mut self, about: &str) -> String {
        let called = self.config.assistant.vocative();
        let pending = &self.reminders.pending;
        let found = if about.is_empty() {
            pending.len().checked_sub(1)
        } else {
            pending
                .iter()
                .enumerate()
                .map(|(index, reminder)| (relevance(about, &reminder.text), index))
                .filter(|(score, _)| *score >= ENOUGH)
                .max_by(|(a, _), (b, _)| a.total_cmp(b))
                .map(|(_, index)| index)
        };
        let Some(index) = found else {
            return format!("Não encontrei esse lembrete{called}.");
        };
        let reminder = self.reminders.pending.remove(index);
        let described = self.reminders.describe(&reminder);
        match self.dismiss(vec![reminder]).await {
            Ok(()) => format!("Pronto{called}. Cancelei {described}."),
            Err(error) => self.memory_failed(&error),
        }
    }

    async fn dismiss(&self, reminders: Vec<Reminder>) -> Result<(), MemoryError> {
        for reminder in reminders {
            match self.reminders.store.dismiss(reminder.id).await {
                Ok(()) | Err(MemoryError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}
