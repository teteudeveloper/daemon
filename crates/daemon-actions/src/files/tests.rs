use std::{
    os::unix::fs::symlink,
    time::{Duration, SystemTime},
};

use super::*;
use crate::{
    runner::fake::FakeRunner,
    testing::{run, summary},
};

/// A home folder of its own, removed at the end.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("daemon-files-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    /// Creates a file, older the later it is created.
    fn file(&self, name: &str, age: u64) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = fs::File::create(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
        path
    }

    fn boundaries(&self) -> Boundaries {
        Boundaries::new(
            std::slice::from_ref(&self.0),
            &[self.0.join("cofre")],
            &self.0,
        )
    }

    fn found(&self, query: &str, kind: Kind) -> Vec<String> {
        search(&self.boundaries(), query, kind)
            .into_iter()
            .map(|found| {
                let path = found.path.strip_prefix(&self.0).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn refusal(result: Result<ToolOutcome, ToolError>) -> String {
    match result {
        Err(ToolError::Refused(reason)) => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn files_are_found_by_spoken_names() {
    let home = Home::new("search");
    home.file("Documents/Contrato_de_Aluguel.pdf", 100);
    home.file("Documents/contrato social.pdf", 50);
    home.file("Downloads/foto da praia.jpg", 10);
    home.file("Downloads/.oculto contrato.pdf", 1);
    home.file("cofre/contrato secreto.pdf", 1);
    home.file("projeto/node_modules/contrato/x.js", 1);
    symlink("/etc", home.0.join("contrato link")).unwrap();

    assert_eq!(
        home.found("contrato de aluguel", Kind::Any),
        ["Documents/Contrato_de_Aluguel.pdf"]
    );
    assert_eq!(
        home.found("pdf do contrato", Kind::Any),
        [
            "Documents/contrato social.pdf",
            "Documents/Contrato_de_Aluguel.pdf"
        ]
    );
    assert_eq!(
        home.found("foto da praia", Kind::File),
        ["Downloads/foto da praia.jpg"]
    );
    assert_eq!(home.found("pdf", Kind::File).len(), 2);
    assert_eq!(
        home.found("a pasta documentos", Kind::Folder),
        ["Documents"]
    );
    assert_eq!(home.found("documentos", Kind::Folder), ["Documents"]);
    for nothing in ["", "o arquivo", "inexistente", "/etc/passwd", "~/cofre"] {
        assert!(home.found(nothing, Kind::Any).is_empty(), "{nothing}");
    }
}

#[test]
fn links_do_not_lead_outside() {
    let home = Home::new("links");
    let boundaries = home.boundaries();
    let inside = home.file("notas.txt", 1);
    home.file("cofre/chave.txt", 1);
    symlink("/etc", home.0.join("fora")).unwrap();
    symlink(home.0.join("cofre"), home.0.join("atalho")).unwrap();
    assert!(boundaries.permits(&inside));
    for path in [
        "fora/passwd",
        "fora",
        "atalho/chave.txt",
        "atalho",
        "cofre/chave.txt",
        "x/../../etc/passwd",
        "..",
    ] {
        assert!(!boundaries.permits(&home.0.join(path)), "{path}");
    }
}

#[tokio::test]
async fn only_files_that_may_run_need_confirmation() {
    let home = Home::new("open");
    home.file("lista.txt", 1);
    home.file("instalar.sh", 1);
    let program = home.file("ferramenta", 1);
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let runner = Arc::new(FakeRunner::new(|_| Ok(String::new())));
    let tool = OpenFile {
        boundaries: home.boundaries(),
        runner: runner.clone(),
    };
    let args = |query: &str| json!({ "query": query });
    let resolved = tool.resolve(args("lista")).await.unwrap();
    assert_eq!(tool.assess(&resolved), Risk::Safe);
    for query in ["instalar", "ferramenta"] {
        let resolved = tool.resolve(args(query)).await.unwrap();
        assert!(matches!(tool.assess(&resolved), Risk::Confirm { .. }));
    }
    // Arguments that skipped the resolution are not accepted.
    assert!(matches!(
        tool.assess(&args("lista")),
        Risk::Forbidden { .. }
    ));

    let outcome = run(&tool, args("lista")).await.unwrap();
    assert_eq!(summary(&outcome), "Pedi para abrir o arquivo lista.txt.");
    let calls = runner.calls.lock().unwrap();
    assert!(calls[0].starts_with("systemd-run --user"));
    assert!(calls[0].ends_with("lista.txt"));
}

#[tokio::test]
async fn trashing_needs_a_single_and_unimportant_target() {
    let home = Home::new("trash");
    let old = home.file("Documents/rascunho velho.txt", 1);
    home.file("a/relatorio.txt", 1);
    home.file("b/relatorio.txt", 2);
    let removed = old.clone();
    let tool = TrashFile {
        boundaries: home.boundaries(),
        runner: Arc::new(FakeRunner::new(move |line| {
            assert!(line.starts_with("gio trash -- /"), "{line}");
            fs::remove_file(&removed).unwrap();
            Ok(String::new())
        })),
    };
    let args = |query: &str| json!({ "query": query });

    let several = refusal(run(&tool, args("relatorio")).await);
    assert!(several.contains("2 itens parecidos"), "{several}");
    let folder = refusal(run(&tool, args("pasta documentos")).await);
    assert!(folder.contains("importante demais"), "{folder}");
    refusal(run(&tool, args("inexistente")).await);
    refusal(run(&tool, args("~/cofre")).await);

    let resolved = tool.resolve(args("rascunho velho")).await.unwrap();
    assert!(matches!(tool.assess(&resolved), Risk::Confirm { .. }));
    assert_eq!(
        tool.describe(&resolved),
        "Vou mover o arquivo rascunho velho.txt, em Documents, para a lixeira."
    );
    let outcome = run(&tool, args("rascunho velho")).await.unwrap();
    assert!(matches!(outcome, ToolOutcome::Verified { .. }));
}

#[test]
fn an_item_replaced_after_the_question_is_left_alone() {
    let home = Home::new("replaced");
    let path = home.file("nota.txt", 1);
    let item = Item::new(path.clone()).unwrap();
    item.check(&home.boundaries()).unwrap();
    // The first file is kept, or its number could be given to the second.
    fs::rename(&path, home.0.join("outra.txt")).unwrap();
    home.file("nota.txt", 1);
    assert!(matches!(
        item.check(&home.boundaries()),
        Err(ToolError::Refused(_))
    ));
}

#[tokio::test]
async fn items_are_moved_and_renamed_without_replacing_others() {
    let home = Home::new("move");
    home.file("nota.txt", 1);
    home.file("Projetos/outra.txt", 1);
    let boundaries = home.boundaries();
    let rename = RenameFile {
        boundaries: boundaries.clone(),
    };
    let args = |name: &str| json!({ "query": "nota", "name": name });
    let outcome = run(&rename, args("Lista de compras")).await.unwrap();
    assert_eq!(summary(&outcome), "O novo nome é Lista de compras.txt.");
    assert!(home.0.join("Lista de compras.txt").exists());

    let relocate = MoveFile { boundaries };
    let args = |query: &str| json!({ "query": query, "folder": "projetos" });
    let outcome = run(&relocate, args("lista de compras")).await.unwrap();
    assert_eq!(
        summary(&outcome),
        "Movi o arquivo Lista de compras.txt para a pasta Projetos."
    );
    assert!(home.0.join("Projetos/Lista de compras.txt").exists());

    home.file("outra.txt", 1);
    let args = json!({ "query": home.0.join("outra.txt"), "folder": "projetos" });
    assert!(refusal(run(&relocate, args).await).contains("já existe"));
    let args = json!({ "query": "projetos", "folder": "projetos" });
    refusal(run(&relocate, args).await);
    for name in ["../fora", ".oculto", " ", "a/b"] {
        let args = json!({ "query": "lista de compras", "name": name });
        assert_eq!(
            refusal(run(&rename, args).await),
            "esse nome não é válido",
            "{name}"
        );
    }
}

#[test]
fn the_most_recent_one_can_be_asked_for() {
    let home = Home::new("newest");
    home.file("contrato.pdf", 500);
    home.file("contrato assinado.pdf", 10);
    home.file("foto.png", 1);
    assert_eq!(
        home.found("pdf mais recente", Kind::Any)[0],
        "contrato assinado.pdf"
    );
    assert_eq!(home.found("contrato", Kind::Any)[0], "contrato.pdf");
    assert_eq!(
        home.found("último contrato", Kind::Any)[0],
        "contrato assinado.pdf"
    );
}

#[tokio::test]
async fn scripts_are_read_before_and_run_with_limits() {
    let home = Home::new("script");
    fs::write(home.file("limpeza.sh", 1), "echo oi\nrm -rf ~\n").unwrap();
    fs::write(home.file("saudacao.sh", 1), "echo oi\n").unwrap();
    home.file("nota.txt", 1);
    let runner = Arc::new(FakeRunner::new(|_| Ok("oi\n".to_owned())));
    let tool = RunFile {
        boundaries: home.boundaries(),
        sandbox: Sandbox {
            runner: runner.clone(),
            home: home.0.clone(),
            protected: Vec::new(),
        },
    };
    for name in ["limpeza", "nota"] {
        let args = tool.resolve(json!({ "query": name })).await.unwrap();
        assert!(
            matches!(tool.assess(&args), Risk::Forbidden { .. }),
            "{name}"
        );
    }
    let outcome = run(&tool, json!({ "query": "script saudacao" })).await;
    assert_eq!(summary(&outcome.unwrap()), "O comando terminou sem erros.");
    let calls = runner.calls.lock().unwrap();
    assert!(calls[0].contains("NoNewPrivileges") && calls[0].contains("-- sh /"));
}
