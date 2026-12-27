use super::*;

const ROUTINES: &str = r#"
[routines]
"modo trabalho" = ["abre o Firefox", "coloca o volume em 30%"]
"boa noite" = ["coloca o volume em 10%", "desliga o computador", "dança um tango"]
"#;

#[tokio::test(start_paused = true)]
async fn a_routine_runs_every_step() {
    let room = Room::with("routine", ROUTINES);
    assert_eq!(
        room.say("Ativa o modo trabalho, por favor.").await,
        ["Pronto, modo trabalho."]
    );
    assert_eq!(room.done().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_routine_never_confirms_by_itself() {
    let room = Room::with("routine-risky", ROUTINES);
    let said = room.say("Boa noite").await.concat();
    assert!(said.contains("precisa da sua confirmação"), "{said}");
    assert!(said.contains("dança um tango"), "{said}");
    assert_eq!(room.done().len(), 1);
}
