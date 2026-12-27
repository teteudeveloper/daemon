use super::*;

fn translation(text: &str) -> String {
    json!({ "text": text }).to_string()
}

#[tokio::test(start_paused = true)]
async fn commands_work_in_other_languages() {
    let room = Room::open("english-command");
    room.model.says(&translation("aumenta o volume"));
    room.model.says(&translation("Done."));
    let said = room.say("[en] turn the volume up").await;
    assert_eq!(room.done().len(), 1);
    assert_eq!(said, ["[am_michael] Done."]);
}

#[tokio::test(start_paused = true)]
async fn risky_actions_are_confirmed_in_the_language_of_the_request() {
    let room = Room::open("english-confirm");
    room.model.says(&translation("desliga o computador"));
    room.model.says(&translation("I will do something risky."));
    let asked = room.say("[en] shut down the computer").await.join(" ");
    assert!(asked.contains("Say confirm or cancel."), "{asked}");
    let again = room.say("[en] yes").await.join(" ");
    assert!(again.contains("didn't get that"), "{again}");
    assert!(room.done().is_empty());
    room.model.says(&translation("Done."));
    room.say("[en] confirm").await;
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_word_of_another_language_does_not_confirm() {
    let room = Room::open("portuguese-confirm");
    room.say("desliga o computador").await;
    room.say("confirm").await;
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancelling_needs_no_model() {
    let room = Room::open("english-cancel");
    room.model.says(&translation("desliga o computador"));
    room.model.says(&translation("I will do something risky."));
    room.say("[en] shut down the computer").await;
    *room.model.offline.lock().unwrap() = true;
    assert_eq!(room.say("[en] cancel").await, ["[am_michael] Cancelled."]);
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_translation_that_loses_details_is_not_spoken() {
    let room = Room::open("english-details");
    let asked = |text| translation(text);
    room.model.says(&asked("Quais são os meus lembretes?"));
    room.model.says(&asked("You have nothing."));
    let said = room.say("[en] what are my reminders").await;
    assert_eq!(said.len(), 1, "{said:?}");

    room.model
        .says(&asked("Me lembra de beber água em 7 minutos"));
    room.model.says(&asked("I will remind you soon."));
    let said = room.say("[en] remind me to drink water in 7 minutes").await;
    assert!(!said.join(" ").contains("soon"), "{said:?}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_in_the_wrong_language_is_translated() {
    let room = Room::open("english-slip");
    room.model.says(&translation("como é o céu de Marte?"));
    room.model
        .says("Ele é cor de rosa, com um pouco de poeira.");
    room.model.says(&translation("It is pink and dusty."));
    let said = room.say("[en] how is the sky of Mars").await;
    assert_eq!(said, ["[am_michael] It is pink and dusty."]);
    let asked = format!("{:?}", room.model.asked.lock().unwrap()[1].messages);
    assert!(asked.contains("Answer only in English"), "{asked}");
}
