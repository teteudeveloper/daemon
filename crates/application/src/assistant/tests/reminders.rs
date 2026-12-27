use super::*;

#[tokio::test(start_paused = true)]
async fn a_reminder_is_spoken_when_it_is_due() {
    let room = Room::open("reminder");
    let said = room.say("Me lembra de beber água em 2 minutos").await;
    assert!(said.concat().contains("Aviso às"), "{said:?}");
    assert!(room.wait(100).await.is_empty());
    let said = room.wait(20).await.concat();
    assert!(
        said.contains("Lembrete") && said.contains("beber água"),
        "{said}"
    );
    assert_eq!(room.notified.lock().unwrap().len(), 1);
    assert!(room.wait(120).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_reminder_is_spoken_with_the_microphone_off() {
    let room = Room::open("reminder-muted");
    room.say("Coloca um timer de um minuto").await;
    room.control(ControlCommand::Mute).await;
    let said = room.wait(70).await.concat();
    assert!(said.contains("O tempo acabou"), "{said}");
    assert_eq!(room.status.borrow().face, Face::Muted);
}

#[tokio::test(start_paused = true)]
async fn a_reminder_waits_for_a_pending_question() {
    let room = Room::open("reminder-question");
    room.say("Coloca um timer de 10 segundos").await;
    room.say("Desliga o computador").await;
    let said = room.wait(20).await.concat();
    let cancelled = said.find("Cancelei").unwrap();
    assert!(said.find("O tempo acabou").unwrap() > cancelled, "{said}");
}

#[tokio::test(start_paused = true)]
async fn reminders_are_listed_and_cancelled() {
    let room = Room::open("reminder-cancel");
    room.say("Me lembra da reunião em 5 minutos").await;
    room.say("Me lembra de ligar para a Ana em 6 minutos").await;
    let said = room.say("Quais são os meus lembretes?").await.concat();
    assert!(
        said.contains("reunião") && said.contains("ligar para a Ana"),
        "{said}"
    );
    let said = room.say("Cancela o lembrete da reunião").await.concat();
    assert!(
        said.contains("Cancelei") && said.contains("reunião"),
        "{said}"
    );
    let said = room.wait(400).await.concat();
    assert!(said.contains("Ana") && !said.contains("reunião"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_agenda_of_a_day_is_told() {
    let room = Room::open("agenda");
    room.say("Marca uma consulta depois de amanhã às 10 da manhã")
        .await;
    let said = room.say("O que eu tenho depois de amanhã?").await.concat();
    assert!(said.contains("uma consulta"), "{said}");
    let said = room.say("O que eu tenho amanhã?").await.concat();
    assert!(said.contains("nada marcado amanhã"), "{said}");
}
