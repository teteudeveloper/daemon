use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::{Captures, Regex};

use super::numbers::percent;
use crate::pattern;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Tell(Topic),
    Volume(VolumeChange),
    Media(MediaAction),
    Power(PowerAction),
    OpenApplication {
        name: String,
    },
    OpenWebsite {
        site: String,
        search: Option<String>,
    },
    CloseApplication {
        name: String,
    },
    ForceClose {
        name: String,
    },
    OpenFile {
        query: String,
        folder: bool,
    },
    FindFile {
        query: String,
    },
    TrashFile {
        query: String,
    },
    RunFile {
        query: String,
    },
    InstallPackage {
        name: String,
    },
    RemovePackage {
        name: String,
    },
    MoveFile {
        query: String,
        folder: String,
    },
    RenameFile {
        query: String,
        name: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Time,
    Date,
    Tomorrow,
    Yesterday,
    Month,
    Year,
    Battery,
    Memory,
    Disk,
    Processor,
    Uptime,
    Graphics,
    Computer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeChange {
    Get,
    Set(u32),
    Up(Option<u32>),
    Down(Option<u32>),
    Mute,
    Unmute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
    Current,
    Forward(u32),
    Back(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Suspend,
    Reboot,
    PowerOff,
}

macro_rules! rule {
    ($name:ident, $source:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| pattern($source));
    };
}

pub fn recognize(request: &str) -> Option<Command> {
    let folded = fold(request);
    let text = without_courtesy(&folded);
    if let Some(command) = website(request, text) {
        return Some(command);
    }
    if has_second_request(text) {
        return None;
    }
    if let Some(command) = rename(request) {
        return Some(command);
    }
    tell(text)
        .map(Command::Tell)
        .or_else(|| volume(text).map(Command::Volume))
        .or_else(|| media(text).map(Command::Media))
        .or_else(|| power(text).map(Command::Power))
        .or_else(|| program(text))
        .or_else(|| file(text))
        .or_else(|| application(text))
}

pub fn without_courtesy(text: &str) -> &str {
    rule!(
        BEFORE,
        r"^(?:(?:por favor|por gentileza|voce pode|voce consegue|pode|poderia|consegue|(?:eu )?(?:quero|queria|gostaria) que voce|agora|entao|ei|e ai|ai) )+"
    );
    rule!(
        AFTER,
        r"(?: (?:por favor|por gentileza|pra mim|para mim|agora|ai|obrigado|obrigada))+$"
    );
    let start = BEFORE.find(text).map_or(0, |found| found.end());
    let text = &text[start..];
    let end = AFTER.find(text).map_or(text.len(), |found| found.start());
    &text[..end]
}

fn has_second_request(text: &str) -> bool {
    rule!(
        SECOND,
        r" (?:e|depois) (?:depois |entao )?(?:abre|abra|abrir|acha|ache|apaga|apague|aumenta|aumente|abaixa|abaixe|bloqueia|busca|coloca|coloque|desliga|desligue|diminui|encontra|encerra|exclui|fecha|feche|joga|manda|me diz|me fala|move|mova|pausa|pause|procura|reinicia|reinicie|renomeia|suspende|toca|toque|instala|instale|desinstala|executa|execute|roda|rode)\b"
    );
    SECOND.is_match(text)
}

fn tell(text: &str) -> Option<Topic> {
    const FILLER: &[&str] = &[
        "a",
        "agora",
        "ai",
        "ainda",
        "amanha",
        "ano",
        "cai",
        "dizer",
        "estava",
        "falar",
        "foi",
        "gente",
        "mesmo",
        "ontem",
        "por",
        "favor",
        "sabe",
        "saber",
        "sera",
        "vai",
        "ser",
        "voce",
        "as",
        "atual",
        "carga",
        "certa",
        "certas",
        "como",
        "computador",
        "cpu",
        "da",
        "data",
        "de",
        "dia",
        "disco",
        "disponivel",
        "diga",
        "diz",
        "do",
        "e",
        "eu",
        "em",
        "esta",
        "estamos",
        "estao",
        "fala",
        "ha",
        "hd",
        "hoje",
        "hora",
        "horas",
        "ligado",
        "livre",
        "livres",
        "me",
        "memoria",
        "mes",
        "meu",
        "minha",
        "na",
        "nivel",
        "no",
        "notebook",
        "o",
        "pc",
        "porcentagem",
        "processador",
        "qual",
        "quanta",
        "quantas",
        "quanto",
        "que",
        "ram",
        "resta",
        "restante",
        "sao",
        "semana",
        "sendo",
        "sistema",
        "sobrando",
        "ssd",
        "status",
        "ta",
        "tem",
        "tempo",
        "tenho",
        "usada",
        "usado",
        "usando",
        "uso",
        "ver",
        "bateria",
        "espaco",
        "armazenamento",
    ];
    rule!(
        GRAPHICS,
        r"^(?:como (?:esta|ta) (?:a )?|(?:qual (?:e )?)?(?:a |o )?(?:temperatura|uso) da )(?:minha )?(?:placa de video|gpu)(?: agora)?$"
    );
    rule!(
        COMPUTER,
        r"^(?:me (?:diz|diga|fala|mostra) )?(?:(?:qual|quais) (?:e |sao |e a |sao as )?)?(?:a |o |as |os )?(?:meu |minha |minhas )?(?:hardware|configuracao|configuracoes|especificacoes|specs|setup)(?: (?:completa|completo))?(?: (?:do|da|desse|deste) (?:meu |minha )?(?:computador|pc|notebook|maquina))?$"
    );
    if GRAPHICS.is_match(text) {
        return Some(Topic::Graphics);
    }
    if COMPUTER.is_match(text) {
        return Some(Topic::Computer);
    }
    if text == "que oracao" {
        return Some(Topic::Time);
    }
    let words: Vec<&str> = text
        .split(' ')
        .map(|word| if word == "oras" { "horas" } else { word })
        .collect();
    if !words.iter().all(|word| FILLER.contains(word)) {
        return None;
    }
    let has = |options: &[&str]| words.iter().any(|word| options.contains(word));
    if let Some(topic) = day(text, has) {
        return Some(topic);
    }
    let mut topics = [
        (Topic::Battery, has(&["bateria"])),
        (Topic::Memory, has(&["memoria", "ram"])),
        (
            Topic::Disk,
            has(&["disco", "espaco", "armazenamento", "ssd", "hd"]),
        ),
        (
            Topic::Processor,
            has(&["processador", "cpu"])
                && has(&[
                    "uso", "usando", "usado", "como", "quanto", "esta", "ta", "status",
                ]),
        ),
        (Topic::Uptime, has(&["ligado"]) && has(&["tempo"])),
        (Topic::Time, has(&["hora", "horas"])),
    ]
    .into_iter()
    .filter_map(|(topic, present)| present.then_some(topic));
    let topic = topics.next()?;
    topics.next().is_none().then_some(topic)
}

fn day(text: &str, has: impl Fn(&[&str]) -> bool) -> Option<Topic> {
    const OTHERS: &[&str] = &[
        "como", "quanto", "quanta", "quantas", "hora", "horas", "bateria", "memoria", "ligado",
        "tempo",
    ];
    let asks = has(&["que", "qual", "diz", "diga", "dizer", "fala", "falar"]);
    if has(OTHERS) || text.ends_with(" de que") || !(asks || has(&["data"])) {
        return None;
    }
    if has(&["dia", "data", "semana"]) {
        return match (has(&["amanha"]), has(&["ontem"]), has(&["foi", "sera"])) {
            (true, false, _) => Some(Topic::Tomorrow),
            (false, true, _) => Some(Topic::Yesterday),
            (false, false, false) => Some(Topic::Date),
            _ => None,
        };
    }
    if !has(&["estamos", "esta", "ta", "e"]) || has(&["amanha", "ontem", "foi", "sera", "vai"]) {
        return None;
    }
    if has(&["mes"]) {
        return Some(Topic::Month);
    }
    has(&["ano"]).then_some(Topic::Year)
}

fn volume(text: &str) -> Option<VolumeChange> {
    rule!(
        SET,
        r"^(?:(?:coloca|coloque|colocar|poe|ponha|por|bota|bote|deixa|deixe|muda|mude|ajusta|ajuste|aumenta|aumente|sobe|suba|abaixa|abaixe|baixa|baixe|diminui|diminua) )?(?:o )?(?:volume|som) (?:(?:em|para|pra|no|na|ate|a) )?(?:o )?(?P<n>.+)$"
    );
    rule!(
        STEP,
        r"^(?:(?P<up>aumenta|aumente|aumentar|sobe|suba|subir)|abaixa|abaixe|abaixar|baixa|baixe|baixar|diminui|diminua|diminuir) (?:mais )?(?:um pouco )?(?:o )?(?:volume|som)(?: um pouco)?(?: mais)?(?: em (?P<n>.+))?$"
    );
    rule!(LOUDER, r"^(?:um pouco )?mais (?P<way>alto|baixo)$");
    rule!(
        COMPLAINT,
        r"^(?:(?:o |esse )?(?:som|volume) (?:ta|esta) (?:muito |meio )?(?P<a>alto|baixo)(?: demais)?|(?:ta|esta) (?:muito |meio )?(?P<b>alto|baixo)(?: demais)? (?:o |esse )?(?:som|volume))(?: (?:diminui|diminua|abaixa|abaixe|baixa|aumenta|aumente|sobe)(?: um pouco| mais)?)?$"
    );
    rule!(
        MUTE,
        r"^(?:(?:muta|mute|mutar|silencia|silencie|silenciar)(?: o)?(?: (?:som|volume|audio|computador))?|(?:tira|tire|corta|corte|desliga|desligue) o (?:som|audio)|deixa (?:no )?mudo)$"
    );
    rule!(
        UNMUTE,
        r"^(?:desmuta|desmute|desmutar|tira do mudo|tira o som do mudo|(?:volta|volte|ativa|ative|liga|ligue)(?: com)? o (?:som|audio))$"
    );
    rule!(
        GET,
        r"^(?:qual (?:e )?(?:o )?(?:nivel do )?|em quanto (?:esta |ta )?(?:o )?|como (?:esta|ta) o |quanto (?:esta|ta) o )volume(?: do som| atual)*$"
    );

    let amount = |found: &Captures<'_>| found.name("n").map(|number| percent(number.as_str()));
    if let Some(found) = STEP.captures(text) {
        let amount = match amount(&found) {
            Some(None) => return None,
            Some(amount) => amount,
            None => None,
        };
        return Some(if found.name("up").is_some() {
            VolumeChange::Up(amount)
        } else {
            VolumeChange::Down(amount)
        });
    }
    if let Some(found) = LOUDER.captures(text) {
        return Some(match &found["way"] {
            "alto" => VolumeChange::Up(None),
            _ => VolumeChange::Down(None),
        });
    }
    if let Some(found) = COMPLAINT.captures(text) {
        let level = found.name("a").or_else(|| found.name("b"))?;
        return Some(match level.as_str() {
            "alto" => VolumeChange::Down(None),
            _ => VolumeChange::Up(None),
        });
    }
    if MUTE.is_match(text) {
        return Some(VolumeChange::Mute);
    }
    if UNMUTE.is_match(text) {
        return Some(VolumeChange::Unmute);
    }
    if GET.is_match(text) {
        return Some(VolumeChange::Get);
    }
    amount(&SET.captures(text)?)?.map(VolumeChange::Set)
}

fn media(text: &str) -> Option<MediaAction> {
    rule!(
        PAUSE,
        r"^(?:(?:pausa|pause|pausar|para|pare|parar) (?:a |o |essa |esse )?(?:musica|video|som|audio|midia|reproducao|spotify)|pausa|pause)$"
    );
    rule!(
        PLAY,
        r"^(?:(?:continua|continue|retoma|retome|toca|toque|tocar|da play|de play|play|volta|volte|despausa)(?: n?[ao])?(?: tocar)?(?: a)? (?:musica|video|audio|midia|reproducao|spotify)|da play|de play|play|despausa)$"
    );
    rule!(
        NEXT,
        r"^(?:proxima|(?:proxima|pula|pule|pular|passa|passe|passar|avanca|avance|muda|mude|troca|troque|toca|vai)(?: de| a| para a| pra| essa| esta)*(?: proxima| proximo)? (?:musica|faixa|video|episodio)|(?:proximo|pula o|pula esse|passa o|passa esse)(?: video| episodio)?)$"
    );
    rule!(
        PREVIOUS,
        r"^(?:(?:(?:volta|volte|voltar|toca|toque|coloca|vai)(?: para a| pra| a)? | o )?(?:musica|faixa|video|episodio) anterior|volta (?:a |uma )(?:musica|faixa))$"
    );
    rule!(
        CURRENT,
        r"^(?:que|qual(?: e)?(?: o nome da| a)?) (?:musica|faixa)(?: e)?(?: essa| esta)?(?: que)?(?: esta| ta)?(?: tocando)?$"
    );
    rule!(
        SKIP,
        r"^(?:(?P<back>volta|volte|voltar|retrocede|recua)|avanca|avance|avancar|adianta|adiante|pula|pule) (?:mais )?(?:uns |umas )?(?P<n>.+?) (?P<unit>segundo|minuto)s?(?: (?:do|da|no|na|o|a|de|desse|nesse) (?:video|filme|episodio|musica|podcast|serie))?$"
    );
    if let Some(found) = SKIP.captures(text) {
        let amount = percent(&found["n"])?;
        let seconds = amount * if &found["unit"] == "minuto" { 60 } else { 1 };
        return Some(if found.name("back").is_some() {
            MediaAction::Back(seconds)
        } else {
            MediaAction::Forward(seconds)
        });
    }
    [
        (&PAUSE, MediaAction::Pause),
        (&PREVIOUS, MediaAction::Previous),
        (&NEXT, MediaAction::Next),
        (&PLAY, MediaAction::Play),
        (&CURRENT, MediaAction::Current),
    ]
    .into_iter()
    .find_map(|(rule, action)| rule.is_match(text).then_some(action))
}

fn website(request: &str, text: &str) -> Option<Command> {
    const SITE: &str = r"(?:youtube|you tube|spotify|netflix|google|github|amazon|mercado livre|twitch|reddit|tiktok|globoplay|prime video|wikipedia|google maps|youtube music)";
    static INSIDE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:abre|abra|entra|entre|acessa|vai) (?:o |a |no |na )?(?P<s>{SITE}) e (?:depois )?(?:pesquisa|pesquise|procura|procure|busca|busque|coloca|coloque|bota|toca|toque|poe) (?:por |pelo |pela )?(?:um |uma |uns |o |a |os |as )?(?P<q>.+)$"
        ))
    });
    static SEARCH: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:pesquisa|pesquise|pesquisar|procura|procure|procurar|busca|busque|buscar|coloca|coloque|bota|bote|poe|toca|toque|tocar|abre|abra|acha|ache|quero (?:ver|ouvir|assistir)) (?:por |pelo |pela )?(?:um |uma |uns |o |a |os |as )?(?P<q>.+?) (?:no|na|pelo|pela) (?P<s>{SITE})$"
        ))
    });
    rule!(
        BROWSER,
        r"^(?:abre|abra|abrir|entra|entre|acessa|acesse) (?:o |a |no |na )?(?:(?:site|pagina) (?:do |da |de )?)?(?P<s>.+?) (?:no|pelo) (?:navegador|chrome|google chrome|firefox|brave)$"
    );
    rule!(
        PAGE,
        r"^(?:(?:abre|abra|abrir) (?:o |a )?(?:site|pagina) (?:do |da |de )?|(?:entra|entre|acessa|acesse) (?:no |na |o |a )?(?:(?:site|pagina) (?:do |da |de )?)?)(?P<s>.+)$"
    );
    rule!(
        ADDRESS,
        r"(?i)^[\s,.]*(?:por favor,? )?(?:abre|abra|abrir|entra|entre|acessa|acesse) (?:(?:o|a|no|na|em) )?(?:(?:site|página|pagina) (?:do |da |de )?)?(?P<s>(?:https?://)?[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:/\S*)?)[\s.!?]*$"
    );
    const VAGUE: &[&str] = &[
        "musica",
        "video",
        "som",
        "volume",
        "audio",
        "conta",
        "minha conta",
    ];

    if let Some(found) = ADDRESS.captures(request) {
        return Some(Command::OpenWebsite {
            site: found["s"].to_owned(),
            search: None,
        });
    }
    if let Some(found) = INSIDE.captures(text).or_else(|| SEARCH.captures(text)) {
        let search = found["q"].to_owned();
        let spoken = &found["s"] == "google" && !text.starts_with("abr");
        if VAGUE.contains(&search.as_str()) || spoken || has_second_request(&search) {
            return None;
        }
        return Some(Command::OpenWebsite {
            site: found["s"].to_owned(),
            search: Some(search),
        });
    }
    if has_second_request(text) {
        return None;
    }
    let found = BROWSER.captures(text).or_else(|| PAGE.captures(text))?;
    Some(Command::OpenWebsite {
        site: found["s"].to_owned(),
        search: None,
    })
}

fn power(text: &str) -> Option<PowerAction> {
    rule!(
        LOCK,
        r"^(?:bloqueia|bloqueie|bloquear|tranca|tranque|trancar) (?:a |o )?(?:tela|computador|pc|notebook|sessao)$"
    );
    rule!(
        SUSPEND,
        r"^(?:(?:suspende|suspenda|suspender) (?:o )?(?:computador|pc|notebook|sistema)|(?:coloca|coloque|bota|bote|poe|ponha) (?:o )?(?:computador|pc|notebook) (?:para|pra) dormir)$"
    );
    rule!(
        REBOOT,
        r"^(?:reinicia|reinicie|reiniciar) (?:o )?(?:computador|pc|notebook|sistema)$"
    );
    rule!(
        POWER_OFF,
        r"^(?:desliga|desligue|desligar) (?:o )?(?:computador|pc|notebook|sistema)$"
    );
    [
        (&LOCK, PowerAction::Lock),
        (&SUSPEND, PowerAction::Suspend),
        (&REBOOT, PowerAction::Reboot),
        (&POWER_OFF, PowerAction::PowerOff),
    ]
    .into_iter()
    .find_map(|(rule, action)| rule.is_match(text).then_some(action))
}

const ITEM: &str = r"(?:arquivo|documento|pasta|pdf|planilha|foto|imagem|video|audio|apresentacao)";

fn file(text: &str) -> Option<Command> {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:abre|abra|abrir|abri|abrisse|mostra|mostre|mostrasse) (?:o |a |meu |minha )?(?P<q>{ITEM}\b.*)$"
        ))
    });
    static TRASH: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:(?:apaga|apague|apagar|exclui|exclua|excluir|deleta|delete|deletar) (?:o |a )?(?P<q>{ITEM} .+)|(?:joga|jogue|jogar|manda|mande|move|mova|mover|coloca|coloque) (?:o |a )?(?P<t>.+) (?:no lixo|na lixeira|(?:para|pra)(?: a| o)? (?:lixeira|lixo)))$"
        ))
    });
    rule!(
        MOVE,
        r"^(?:move|mova|mover|transfere|transfira) (?:o |a )?(?P<q>.+) (?:para|pra) (?:a |o )?(?:pasta )?(?P<f>.+)$"
    );
    rule!(
        FIND,
        r"^(?:procura|procure|procurar|busca|busque|buscar|acha|ache|achar|encontra|encontre|encontrar|localiza|localize|onde esta|onde ta|cade) (?:por |pelo |pela )?(?:o |a |meu |minha )?(?P<q>.+)$"
    );
    rule!(ELSEWHERE, r"\b(?:internet|google|web|youtube|site)\b");

    if let Some(found) = OPEN.captures(text) {
        let query = found["q"].to_owned();
        let folder = query == "pasta" || query.starts_with("pasta ");
        return Some(Command::OpenFile { query, folder });
    }
    if let Some(found) = TRASH.captures(text) {
        let query = found.name("q").or_else(|| found.name("t"))?;
        return Some(Command::TrashFile {
            query: query.as_str().to_owned(),
        });
    }
    if let Some(found) = MOVE.captures(text) {
        return Some(Command::MoveFile {
            query: found["q"].to_owned(),
            folder: found["f"].to_owned(),
        });
    }
    let query = FIND.captures(text)?["q"].to_owned();
    (!ELSEWHERE.is_match(&query)).then_some(Command::FindFile { query })
}

fn rename(request: &str) -> Option<Command> {
    rule!(
        RENAME,
        r"(?i)^[\s,.]*(?:por favor,? |pode )?(?:renomeia|renomeie|renomear) (?:o |a )?(?P<q>.+?) (?:para|pra|como) (?P<n>[^,]+?)(?:,? por favor)?[\s.!?]*$"
    );
    let found = RENAME.captures(request)?;
    Some(Command::RenameFile {
        query: found["q"].to_owned(),
        name: found["n"].to_owned(),
    })
}

fn program(text: &str) -> Option<Command> {
    rule!(
        RUN,
        r"^(?:executa|execute|executar|roda|rode|rodar) (?:o |a |meu |minha )?(?P<q>(?:script|arquivo|programa) .+)$"
    );
    rule!(
        INSTALL,
        r"^(?:instala|instale|instalar) (?:o |a )?(?:(?:programa|aplicativo|pacote|app) )?(?P<q>.+)$"
    );
    rule!(
        REMOVE,
        r"^(?:(?:desinstala|desinstale|desinstalar) (?:o |a )?(?:(?:programa|aplicativo|pacote|app) )?|(?:remove|remova|remover) (?:o )?(?:programa|aplicativo|pacote|app) )(?P<q>.+)$"
    );
    let found = |rule: &Regex| rule.captures(text).map(|found| found["q"].to_owned());
    let name = |rule| found(rule).filter(|name| name.split(' ').count() <= 4);
    if let Some(query) = found(&RUN) {
        return Some(Command::RunFile { query });
    }
    if let Some(name) = name(&INSTALL) {
        return Some(Command::InstallPackage { name });
    }
    name(&REMOVE).map(|name| Command::RemovePackage { name })
}

fn application(text: &str) -> Option<Command> {
    rule!(
        FORCE,
        r"^(?:(?:forca|force|forcar) (?:o )?(?:encerramento|fechamento|encerrar|fechar)(?: de| do| da| o| a)?|(?:mata|mate|matar)(?: o| a)?(?: processo (?:do|da|de))?) (?P<name>.+)$"
    );
    rule!(
        CLOSE,
        r"^(?:fecha|feche|fechar|fechasse|encerra|encerre|encerrar) (?:o |a |os |as )?(?P<name>.+)$"
    );
    rule!(
        OPEN,
        r"^(?:abre|abra|abrir|abri|abrisse|inicia|inicie|iniciar) (?:o |a |os |as |meu |minha )?(?P<name>.+)$"
    );
    rule!(
        MENTION,
        r"^(?:ele|ela|eles|elas|isso|isto|esse|essa|este|esta|aquele|aquela|aquilo)\b"
    );
    rule!(KIND, r"^(?:navegador|programa|aplicativo|app) ");
    let name = |rule: &Regex| {
        let name = &rule.captures(text)?["name"];
        let bare = KIND.replace(name, "");
        let name = if bare.starts_with("padrao") {
            name
        } else {
            &bare
        };
        (!MENTION.is_match(name)).then(|| name.to_owned())
    };
    if let Some(name) = name(&FORCE) {
        return Some(Command::ForceClose { name });
    }
    if let Some(name) = name(&CLOSE) {
        return Some(Command::CloseApplication { name });
    }
    name(&OPEN).map(|name| Command::OpenApplication { name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(cases: &[(&str, Command)]) {
        for (request, command) in cases {
            assert_eq!(recognize(request).as_ref(), Some(command), "{request}");
        }
    }

    #[test]
    fn questions_about_the_computer() {
        use Topic::*;
        for (request, topic) in [
            ("que horas são?", Time),
            ("que oras são?", Time),
            ("que oração.", Time),
            ("Me diz as horas, por favor.", Time),
            ("que dia é hoje?", Date),
            ("qual é a data de hoje?", Date),
            ("que dia da semana é hoje", Date),
            ("qual dia é hoje?", Date),
            ("hoje é que dia mesmo?", Date),
            ("hoje é qual dia da semana?", Date),
            ("você sabe que dia é hoje?", Date),
            ("me fala a data", Date),
            ("amanhã é que dia?", Tomorrow),
            ("que dia vai ser amanhã?", Tomorrow),
            ("que dia foi ontem?", Yesterday),
            ("em que mês estamos?", Month),
            ("em que ano a gente está?", Year),
            ("você sabe me dizer as horas?", Time),
            ("como está a bateria?", Battery),
            ("Quanto tem de bateria?", Battery),
            ("quanta memória livre eu tenho?", Memory),
            ("qual o uso de memória RAM", Memory),
            ("quanto espaço livre tem no disco?", Disk),
            ("qual é o uso do processador?", Processor),
            ("há quanto tempo o computador está ligado?", Uptime),
        ] {
            assert_eq!(recognize(request), Some(Command::Tell(topic)), "{request}");
        }
    }

    #[test]
    fn indirect_requests() {
        let open = |name: &str| Command::OpenApplication {
            name: name.to_owned(),
        };
        check(&[
            (
                "eu queria que você abrisse o navegador Firefox para mim",
                open("firefox"),
            ),
            ("abre o navegador", open("navegador")),
            ("abre o navegador padrão", open("navegador padrao")),
            (
                "tá muito alto esse som, diminui um pouco",
                Command::Volume(VolumeChange::Down(None)),
            ),
            (
                "o volume está baixo",
                Command::Volume(VolumeChange::Up(None)),
            ),
        ]);
        for request in ["agora abre ele", "fecha isso", "abre esse arquivo"] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn programs() {
        let run = |query: &str| Command::RunFile {
            query: query.to_owned(),
        };
        let install = |name: &str| Command::InstallPackage {
            name: name.to_owned(),
        };
        let remove = |name: &str| Command::RemovePackage {
            name: name.to_owned(),
        };
        check(&[
            ("executa o script backup", run("script backup")),
            ("instala o VLC, por favor", install("vlc")),
            ("instala o programa OBS Studio", install("obs studio")),
            ("desinstala o VLC", remove("vlc")),
            ("remove o aplicativo gimp", remove("gimp")),
        ]);
        assert_eq!(recognize("roda o comando df"), None);
        assert_eq!(
            recognize("instala tudo o que eu preciso para programar"),
            None
        );
    }

    #[test]
    fn volume_changes() {
        use VolumeChange::*;
        for (request, change) in [
            ("aumenta o volume", Up(None)),
            ("aumenta um pouco o volume, por favor", Up(None)),
            ("aumenta o volume em 20%", Up(Some(20))),
            ("mais baixo", Down(None)),
            ("diminui o som", Down(None)),
            ("abaixa o volume para 30%.", Set(30)),
            ("coloca o volume em cinquenta por cento", Set(50)),
            ("volume 70", Set(70)),
            ("volume no máximo", Set(100)),
            ("silencia o som", Mute),
            ("muta", Mute),
            ("tira do mudo", Unmute),
            ("volta o som", Unmute),
            ("qual é o volume?", Get),
            ("em quanto está o volume", Get),
        ] {
            assert_eq!(
                recognize(request),
                Some(Command::Volume(change)),
                "{request}"
            );
        }
    }

    #[test]
    fn media_and_power() {
        use Command::{Media, Power};
        check(&[
            ("pausa a música", Media(MediaAction::Pause)),
            ("Para a música.", Media(MediaAction::Pause)),
            ("continua a música", Media(MediaAction::Play)),
            ("dá play no Spotify", Media(MediaAction::Play)),
            ("próxima música", Media(MediaAction::Next)),
            ("pula essa música", Media(MediaAction::Next)),
            ("passa para a próxima faixa", Media(MediaAction::Next)),
            ("volta a música anterior", Media(MediaAction::Previous)),
            ("que música é essa?", Media(MediaAction::Current)),
            ("que música está tocando", Media(MediaAction::Current)),
            ("bloqueia a tela", Power(PowerAction::Lock)),
            (
                "coloca o computador pra dormir",
                Power(PowerAction::Suspend),
            ),
            ("Reinicia o computador!", Power(PowerAction::Reboot)),
            ("pode desligar o computador?", Power(PowerAction::PowerOff)),
        ]);
    }

    #[test]
    fn applications_and_files() {
        let text = str::to_owned;
        check(&[
            (
                "abre o Google Chrome",
                Command::OpenApplication {
                    name: text("google chrome"),
                },
            ),
            (
                "Fecha o Spotify, por favor.",
                Command::CloseApplication {
                    name: text("spotify"),
                },
            ),
            (
                "força o fechamento do Discord",
                Command::ForceClose {
                    name: text("discord"),
                },
            ),
            (
                "abre a pasta Downloads",
                Command::OpenFile {
                    query: text("pasta downloads"),
                    folder: true,
                },
            ),
            (
                "abre o PDF do contrato",
                Command::OpenFile {
                    query: text("pdf do contrato"),
                    folder: false,
                },
            ),
            (
                "onde está o meu currículo?",
                Command::FindFile {
                    query: text("meu curriculo"),
                },
            ),
            (
                "apaga o arquivo rascunho velho",
                Command::TrashFile {
                    query: text("arquivo rascunho velho"),
                },
            ),
            (
                "joga a pasta Projetos na lixeira",
                Command::TrashFile {
                    query: text("pasta projetos"),
                },
            ),
            (
                "move o arquivo nota para a pasta Documentos",
                Command::MoveFile {
                    query: text("arquivo nota"),
                    folder: text("documentos"),
                },
            ),
            (
                "Renomeia o arquivo nota para Lista de Férias, por favor.",
                Command::RenameFile {
                    query: text("arquivo nota"),
                    name: text("Lista de Férias"),
                },
            ),
        ]);
    }

    #[test]
    fn everything_else_is_left_to_the_model() {
        for request in [
            "",
            "não desliga o computador",
            "não abre o Chrome",
            "desliga",
            "desliga a luz da sala",
            "reinicia",
            "como desligar o computador?",
            "abre o Chrome e aumenta o volume",
            "renomeia o rascunho para notas e depois abre",
            "acha o PDF mais recente e abre",
            "apaga tudo",
            "apaga todas as memórias",
            "qual bateria devo comprar?",
            "que horas começa o jogo?",
            "como está o dia hoje",
            "hoje é dia de que?",
            "que dia é o Natal?",
            "que ano foi?",
            "procura receitas na internet",
            "aumenta o volume em muito",
            "toca uma música do Djavan",
            "para de ouvir",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn websites_are_opened_and_searched() {
        let site = |site: &str, search: Option<&str>| {
            Some(Command::OpenWebsite {
                site: site.to_owned(),
                search: search.map(str::to_owned),
            })
        };
        for (request, expected) in [
            ("Abre o YouTube no navegador.", site("youtube", None)),
            ("entra no GitHub", site("github", None)),
            ("abre o site da Netflix", site("netflix", None)),
            ("abre teteu.dev", site("teteu.dev", None)),
            (
                "coloca um vídeo de lo-fi no YouTube",
                site("youtube", Some("video de lo fi")),
            ),
            (
                "abre o YouTube e procura por receita de bolo",
                site("youtube", Some("receita de bolo")),
            ),
            (
                "toca Charlie Brown no Spotify, por favor",
                site("spotify", Some("charlie brown")),
            ),
        ] {
            assert_eq!(recognize(request), expected, "{request}");
        }
        let name = |name: &str| {
            Some(Command::OpenApplication {
                name: name.to_owned(),
            })
        };
        assert_eq!(recognize("abre o YouTube"), name("youtube"));
        assert_eq!(recognize("abre o VS Code"), name("vs code"));
        assert_eq!(recognize("pesquisa o preço do dólar no Google"), None);
        assert_eq!(recognize("toca a música no Spotify"), None);
    }

    #[test]
    fn what_is_playing_can_be_skipped() {
        for (request, action) in [
            ("volta dez segundos do vídeo", MediaAction::Back(10)),
            ("avança 30 segundos", MediaAction::Forward(30)),
            ("pula um minuto do filme", MediaAction::Forward(60)),
            ("próximo vídeo", MediaAction::Next),
            ("volta a música", MediaAction::Previous),
            ("vídeo anterior", MediaAction::Previous),
        ] {
            assert_eq!(
                recognize(request),
                Some(Command::Media(action)),
                "{request}"
            );
        }
    }
}
