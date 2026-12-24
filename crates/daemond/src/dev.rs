//! Commands to evaluate the voice and the hearing during development.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use daemon_actions::SystemRunner;
use daemon_audio::Microphone;
use daemon_brain::commands::recognize;
use daemon_config::{Config, XdgPaths};
use daemon_domain::{
    action::{ToolContext, ToolOutcome},
    approval::{Decision, propose},
    audio::AudioClip,
    language::Language,
    listening::SpeechEvent,
    speech::{SpeechToText, SttHint, SttPass},
};
use daemon_speech::Whisper;

use crate::{
    commands, engines,
    orchestrator::{matcher, second_look},
    voice::Voice,
};

/// Covers what the first stage must read well: numbers, times, acronyms and
/// English terms.
const PHRASES: [&str; 20] = [
    "Boa tarde, senhor Carlos. O sistema está pronto.",
    "São 14:30, senhor Carlos.",
    "A reunião é às 9h15 e termina às 13:00.",
    "Hoje é 24/12/2026, véspera de Natal.",
    "O notebook tem 8GB de memória RAM e 16 processadores.",
    "A GPU está com 6 GB, a 62°C, e a CPU em 3,5%.",
    "O disco tem 1,2 TB livres, cerca de 45% do total.",
    "A compra ficou em R$ 1.234,56.",
    "O dólar está em R$ 5,42.",
    "Encontrei 2 pastas, 21 fotos e 1 arquivo.",
    "O arquivo relatorio.pdf foi movido para a lixeira.",
    "Vou mover a pasta Projetos para a lixeira. Confirma, senhor Carlos?",
    "Abrindo o Firefox e o Visual Studio Code.",
    "O Spotify está tocando agora no fone Bluetooth.",
    "O download terminou. A velocidade média foi de 50 MB/s.",
    "Não consegui acessar o GitHub, porque a rede Wi-Fi está desconectada.",
    "O volume está em 40%. Quer que eu aumente?",
    "A atualização do Linux instalou 137 pacotes em 4 minutos.",
    "O endereço IP desta máquina é 192.168.0.10.",
    "Não tenho certeza, senhor Carlos. Prefiro verificar antes de responder.",
];

/// Runs a written request. What needs confirmation is described but never done.
pub async fn try_request(config: &Config, request: &str) -> Result<()> {
    let Some(command) = recognize(request) else {
        bail!("pedido não reconhecido pelos comandos diretos");
    };
    let started = Instant::now();
    let paths = XdgPaths::from_env()?;
    let tools = engines::tools(
        &engines::boundaries(config, &paths),
        &Arc::new(SystemRunner),
    );
    let (name, args) = commands::request(command);
    println!("{name} {args}");
    let tool = tools
        .iter()
        .find(|tool| tool.spec().name == name)
        .context("ferramenta inexistente")?;
    match propose(tool.as_ref(), args).await? {
        Decision::Approved(action) => {
            println!("livre: {}", action.args());
            let context = ToolContext {
                timeout: Duration::from_secs(15),
                working_directory: PathBuf::from("/"),
            };
            let (kind, data) = match tool.execute(action, context).await? {
                ToolOutcome::Verified { data } => ("verificado", data),
                ToolOutcome::Unverified { data, .. } => ("não verificado", data),
            };
            println!("{kind} em {:?}: {data}", started.elapsed());
        }
        Decision::NeedsConfirmation(pending) => {
            println!("pede confirmação, não executado: {}", pending.description());
        }
        Decision::Forbidden { reason } => println!("recusado: {reason}"),
    }
    Ok(())
}

pub async fn say(
    config: &Config,
    voice: Option<&str>,
    out: Option<&Path>,
    text: &str,
) -> Result<()> {
    let voice = open(config, voice).await?;
    match out {
        Some(file) => write_wav(&voice, text, file).await,
        None => voice.say(text).await,
    }
}

pub async fn test_voice(config: &Config, voice: Option<&str>, out: Option<&Path>) -> Result<()> {
    let voice = open(config, voice).await?;
    if let Some(directory) = out {
        std::fs::create_dir_all(directory)
            .with_context(|| format!("não foi possível criar {}", directory.display()))?;
    }
    for (index, phrase) in PHRASES.iter().enumerate() {
        println!("{:>2}. {phrase}", index + 1);
        match out {
            Some(directory) => {
                write_wav(
                    &voice,
                    phrase,
                    &directory.join(format!("{:02}.wav", index + 1)),
                )
                .await?;
            }
            None => voice.say(phrase).await?,
        }
    }
    Ok(())
}

async fn open(config: &Config, voice: Option<&str>) -> Result<Voice> {
    let environment = engines::onnx_environment()?;
    engines::voice(config, &XdgPaths::from_env()?, &environment, voice).await
}

/// What each model understood from a clip, and whether it was the name.
async fn examine(config: &Config, whisper: &Whisper, clip: &AudioClip) -> Result<bool> {
    let first_look = matcher(config);
    let second_look = second_look(config, &first_look);
    let mut called = true;
    for (pass, matcher) in [(SttPass::Wake, first_look), (SttPass::Full, second_look)] {
        let started = Instant::now();
        let hint = SttHint {
            pass,
            default_language: Language::from_tag(&config.assistant.default_language),
            assistant_name: Some(config.assistant.name.clone()),
        };
        let transcript = whisper.transcribe(clip.clone(), hint).await?;
        let found = matcher.find(&transcript.text).is_some();
        // As in the service, both models must agree.
        called &= found;
        println!(
            "  {pass:?}: {} [{} {:.2}, {} ms] {}",
            if found { "NOME" } else { "----" },
            transcript.language,
            transcript.language_confidence,
            started.elapsed().as_millis(),
            transcript.text
        );
    }
    Ok(called)
}

pub async fn hear(config: &Config, files: &[PathBuf]) -> Result<()> {
    let whisper = engines::transcriber(config, &XdgPaths::from_env()?).await?;
    let mut called = 0;
    for file in files {
        println!("{}", file.display());
        let mut reader = hound::WavReader::open(file)?;
        let samples = reader
            .samples::<i16>()
            .map(|sample| sample.map(|sample| f32::from(sample) / f32::from(i16::MAX)))
            .collect::<Result<Vec<_>, _>>()?;
        let clip = AudioClip::new(samples, reader.spec().sample_rate)?;
        called += usize::from(examine(config, &whisper, &clip).await?);
    }
    println!("nome reconhecido em {called} de {}", files.len());
    Ok(())
}

pub async fn test_wake(config: &Config) -> Result<()> {
    let paths = XdgPaths::from_env()?;
    let whisper = engines::transcriber(config, &paths).await?;
    let (_microphone, mut events) = Microphone::start(
        engines::onnx_environment()?,
        paths.models_dir().join("silero/silero_vad.onnx"),
    )?;
    println!("Pode falar. Ctrl+C encerra.");
    let (mut called, mut total) = (0, 0);
    while let Some(event) = events.recv().await {
        if let SpeechEvent::Finished { clip, .. } = event {
            total += 1;
            called += usize::from(examine(config, &whisper, &clip).await?);
            println!("nome reconhecido em {called} de {total}");
        }
    }
    Ok(())
}

async fn write_wav(voice: &Voice, text: &str, file: &Path) -> Result<()> {
    let started = Instant::now();
    let mut first = None;
    let mut writer = None;
    let mut samples = 0;
    let mut sample_rate = 1;
    for sentence in voice.normalizer.normalize(text)?.sentences() {
        let clip = voice.tts.synthesize(&sentence, &voice.id).await?;
        first.get_or_insert_with(|| started.elapsed());
        sample_rate = clip.sample_rate();
        samples += clip.samples().len();
        let writer = match &mut writer {
            Some(writer) => writer,
            empty => empty.insert(hound::WavWriter::create(
                file,
                hound::WavSpec {
                    channels: 1,
                    sample_rate,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )?),
        };
        for sample in clip.samples() {
            writer.write_sample((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)?;
        }
    }
    if let Some(writer) = writer {
        writer.finalize()?;
    }
    println!(
        "    {:.1} s de áudio; primeira frase em {} ms, tudo em {} ms",
        samples as f64 / f64::from(sample_rate),
        first.unwrap_or_default().as_millis(),
        started.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use daemon_domain::normalize::Normalizer;

    use super::*;

    #[test]
    fn every_test_phrase_can_be_read() {
        let pronunciations = daemon_config::parse_pronunciations("").unwrap();
        let normalizer = Normalizer::new(pronunciations);
        for phrase in PHRASES {
            let text = normalizer.normalize(phrase).unwrap();
            assert!(
                !text.as_str().contains(|c: char| c.is_numeric()),
                "{phrase}"
            );
        }
    }
}
